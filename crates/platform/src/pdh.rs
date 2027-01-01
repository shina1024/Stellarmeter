use std::{mem::size_of, rc::Rc};
use windows::{
    Win32::System::Performance::{
        PDH_COUNTER_PATH_ELEMENTS_W, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT,
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
        PDH_PATH_WBEM_NONE, PDH_RAW_COUNTER, PDH_RAW_COUNTER_ITEM_W, PdhAddCounterW,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhGetRawCounterArrayW, PdhGetRawCounterValue, PdhMakeCounterPathW, PdhOpenQueryW,
    },
    core::{PCWSTR, PWSTR},
};

const PDH_FMT_NOCAP100: u32 = 0x8000;

pub struct RawItem {
    pub name: String,
    pub raw_value: i64,
    pub status: u32,
}

pub struct Query(PDH_HQUERY);

pub struct Counter {
    query: Rc<Query>,
    handle: PDH_HCOUNTER,
}

impl Counter {
    pub fn collect_query(&self) -> bool {
        // SAFETY: Each counter keeps its parent query open until the last counter is dropped.
        unsafe { PdhCollectQueryData(self.query.0) == 0 }
    }

    pub fn raw_value(&self, first_instance: bool) -> Option<u64> {
        raw_value(self.handle, first_instance)
    }

    pub fn raw_array_items(&self) -> Option<Vec<RawItem>> {
        raw_array_items(self.handle)
    }

    pub fn formatted_array(&self) -> Option<Vec<(String, f64, u32)>> {
        formatted_array(self.handle)
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle was returned by PdhOpenQueryW and is closed once here.
            unsafe {
                let _ = PdhCloseQuery(self.0);
            }
        }
    }
}

impl Query {
    pub fn open() -> Option<Rc<Self>> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: query is a valid output pointer and the data source is the live local machine.
        (unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } == 0)
            .then(|| Rc::new(Query(query)))
    }

    pub fn add_english_counter(
        self: &Rc<Self>,
        object: &str,
        counter: &str,
        instance: Option<&str>,
    ) -> Option<Counter> {
        let path = make_path(object, counter, instance)?;
        let mut handle = PDH_HCOUNTER::default();
        // SAFETY: query is open and path is a NUL-terminated UTF-16 counter path.
        let status =
            unsafe { PdhAddEnglishCounterW(self.0, PCWSTR(path.as_ptr()), 0, &mut handle) };
        (status == 0).then(|| Counter {
            query: Rc::clone(self),
            handle,
        })
    }

    pub fn add_counter(
        self: &Rc<Self>,
        object: &str,
        counter: &str,
        instance: Option<&str>,
    ) -> Option<Counter> {
        if let Some(handle) = self.add_english_counter(object, counter, instance) {
            return Some(handle);
        }
        let path = make_path(object, counter, instance)?;
        let mut handle = PDH_HCOUNTER::default();
        // SAFETY: query is open and path is a NUL-terminated UTF-16 counter path.
        let status = unsafe { PdhAddCounterW(self.0, PCWSTR(path.as_ptr()), 0, &mut handle) };
        (status == 0).then(|| Counter {
            query: Rc::clone(self),
            handle,
        })
    }
}

fn make_path(object: &str, counter: &str, instance: Option<&str>) -> Option<Vec<u16>> {
    let mut object = wide(object);
    let mut counter = wide(counter);
    let mut instance = instance.map(wide);
    let elements = PDH_COUNTER_PATH_ELEMENTS_W {
        szMachineName: PWSTR::null(),
        szObjectName: PWSTR(object.as_mut_ptr()),
        szInstanceName: instance
            .as_mut()
            .map_or(PWSTR::null(), |value| PWSTR(value.as_mut_ptr())),
        szParentInstance: PWSTR::null(),
        dwInstanceIndex: 0,
        szCounterName: PWSTR(counter.as_mut_ptr()),
    };
    let mut path = vec![0u16; 2048];
    let mut size = u32::try_from(path.len()).ok()?;
    // SAFETY: all string pointers in elements are NUL-terminated and live for this call.
    let status = unsafe {
        PdhMakeCounterPathW(
            &elements,
            Some(PWSTR(path.as_mut_ptr())),
            &mut size,
            PDH_PATH_WBEM_NONE,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    path.truncate((size as usize).saturating_sub(1));
    Some(path)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn raw_value(counter: PDH_HCOUNTER, first_instance: bool) -> Option<u64> {
    if first_instance {
        let items = raw_array(counter)?;
        items.first().map(|(_, value)| *value)
    } else {
        let mut raw = PDH_RAW_COUNTER::default();
        // SAFETY: raw is a writable PDH_RAW_COUNTER and counter belongs to an open query.
        let status = unsafe { PdhGetRawCounterValue(counter, None, &mut raw) };
        (status == 0 && valid_status(raw.CStatus)).then_some(raw.FirstValue as u64)
    }
}

fn raw_array(counter: PDH_HCOUNTER) -> Option<Vec<(String, u64)>> {
    Some(
        raw_array_items(counter)?
            .into_iter()
            .filter(|item| valid_status(item.status))
            .map(|item| (item.name, item.raw_value as u64))
            .collect(),
    )
}

fn raw_array_items(counter: PDH_HCOUNTER) -> Option<Vec<RawItem>> {
    let mut size = 0u32;
    let mut count = 0u32;
    // SAFETY: the null-buffer call only requests the required byte size.
    let status = unsafe { PdhGetRawCounterArrayW(counter, &mut size, &mut count, None) };
    if status != PDH_MORE_DATA || size == 0 {
        return None;
    }
    let item_size = size_of::<PDH_RAW_COUNTER_ITEM_W>();
    let mut buffer = vec![PDH_RAW_COUNTER_ITEM_W::default(); (size as usize).div_ceil(item_size)];
    // SAFETY: buffer is aligned and large enough for the byte size reported above.
    let status = unsafe {
        PdhGetRawCounterArrayW(counter, &mut size, &mut count, Some(buffer.as_mut_ptr()))
    };
    if status != 0 || count == 0 {
        return None;
    }
    let mut values = Vec::with_capacity(count as usize);
    for item in &buffer[..count as usize] {
        let raw = item.RawValue;
        // SAFETY: PDH fills each item name with a NUL-terminated string inside the buffer.
        let name = unsafe { item.szName.to_string() }.ok()?;
        values.push(RawItem {
            name,
            raw_value: raw.FirstValue,
            status: raw.CStatus,
        });
    }
    Some(values)
}

fn formatted_array(counter: PDH_HCOUNTER) -> Option<Vec<(String, f64, u32)>> {
    let format = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100);
    let mut size = 0u32;
    let mut count = 0u32;
    // SAFETY: the null-buffer call only requests the required byte size.
    let status =
        unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None) };
    if status != PDH_MORE_DATA || size == 0 {
        return None;
    }
    let item_size = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let mut buffer =
        vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (size as usize).div_ceil(item_size)];
    // SAFETY: buffer is aligned and large enough for the byte size reported above.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            format,
            &mut size,
            &mut count,
            Some(buffer.as_mut_ptr()),
        )
    };
    if status != 0 || count == 0 {
        return None;
    }
    let mut values = Vec::with_capacity(count as usize);
    for item in &buffer[..count as usize] {
        // SAFETY: PDH fills each item name with a NUL-terminated string inside the buffer.
        let name = unsafe { item.szName.to_string() }.ok()?;
        let status = item.FmtValue.CStatus;
        // SAFETY: PDH_FMT_DOUBLE makes the doubleValue union member active for valid values.
        let value = if valid_status(status) {
            unsafe { item.FmtValue.Anonymous.doubleValue }
        } else {
            0.0
        };
        values.push((name, value, status));
    }
    Some(values)
}

pub fn valid_status(status: u32) -> bool {
    status == PDH_CSTATUS_VALID_DATA || status == PDH_CSTATUS_NEW_DATA
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdh_builds_counter_paths_with_and_without_instances() {
        let without =
            String::from_utf16_lossy(&make_path("System", "Processes", None).expect("path"));
        assert_eq!(without, r"\System\Processes");
        let with = String::from_utf16_lossy(
            &make_path("Processor", "% Processor Time", Some("_Total")).expect("path"),
        );
        assert_eq!(with, r"\Processor(_Total)\% Processor Time");
    }
}
