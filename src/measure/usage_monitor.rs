use super::pdh::{self, Query, RawItem};
use crate::ini::Options;
use anyhow::Result;
use std::{
    collections::HashMap,
    mem::size_of,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Performance::{PDH_HCOUNTER, PdhCollectQueryData},
    },
};

const UPDATE_RATE: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CounterKey {
    category: String,
    counter: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexType {
    Instance,
    Sum,
    Average,
    Count,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockType {
    None,
    Blacklist,
    Whitelist,
}

#[derive(Clone, Debug, PartialEq)]
struct Config {
    category: String,
    counter: String,
    name: String,
    index_type: IndexType,
    index: i32,
    raw_value: bool,
    percent: bool,
    rollup: bool,
    block_type: BlockType,
    block_list: Vec<String>,
    pid_to_name: bool,
    max_value: f64,
}

#[derive(Clone)]
struct CounterInstance {
    name: String,
    value: f64,
    raw_value: i64,
    total: Option<f64>,
}

impl Default for CounterInstance {
    fn default() -> Self {
        Self {
            name: String::new(),
            value: 0.0,
            raw_value: 0,
            total: Some(0.0),
        }
    }
}

struct CounterData {
    by_name: HashMap<String, CounterInstance>,
    by_usage: Vec<CounterInstance>,
    sum: f64,
    average: f64,
    total: Option<f64>,
}

struct Snapshot {
    raw: Vec<RawItem>,
    values: Vec<f64>,
    has_values: bool,
}

impl Snapshot {
    fn empty() -> Arc<Self> {
        Arc::new(Self {
            raw: Vec::new(),
            values: Vec::new(),
            has_values: false,
        })
    }
}

struct CachedCounter {
    query: Option<Query>,
    counter: PDH_HCOUNTER,
    snapshot: Arc<Snapshot>,
    last_collect: Option<Instant>,
}

// SAFETY: PDH handles are only used while the cache Mutex is held.
unsafe impl Send for CachedCounter {}

impl CachedCounter {
    fn new(category: &str, counter: &str) -> Self {
        let mut cached = Self {
            query: None,
            counter: PDH_HCOUNTER::default(),
            snapshot: Snapshot::empty(),
            last_collect: None,
        };
        cached.reopen(category, counter);
        cached
    }

    fn reopen(&mut self, category: &str, counter: &str) {
        if let Some((query, handle)) = open_counter(category, counter) {
            self.query = Some(query);
            self.counter = handle;
        }
    }

    fn snapshot(&mut self, category: &str, counter: &str) -> Arc<Snapshot> {
        let now = Instant::now();
        let due = self
            .last_collect
            .is_none_or(|last| now.duration_since(last) >= UPDATE_RATE);
        if due {
            if self.query.is_none() {
                self.reopen(category, counter);
            }
            if self.query.is_some() {
                self.collect();
            }
            self.last_collect = Some(now);
        }
        Arc::clone(&self.snapshot)
    }

    fn collect(&mut self) {
        let Some(query) = &self.query else {
            return;
        };
        // SAFETY: query is an open PDH query owned by this cache entry.
        if unsafe { PdhCollectQueryData(query.0) } != 0 {
            return;
        }
        let Some(raw) = pdh::raw_array_items(self.counter) else {
            return;
        };
        let formatted = pdh::formatted_array(self.counter);
        let has_values = formatted.is_some();
        let values = formatted
            .as_ref()
            .map_or_else(|| vec![0.0; raw.len()], |items| match_values(&raw, items));
        self.snapshot = Arc::new(Snapshot {
            raw,
            values,
            has_values,
        });
    }
}

struct Cache(HashMap<CounterKey, CachedCounter>);

// SAFETY: all PDH handles inside the cache are only accessed under its Mutex.
unsafe impl Send for Cache {}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache(HashMap::new())))
}

fn get_snapshot(category: &str, counter: &str) -> Arc<Snapshot> {
    let key = CounterKey {
        category: category.to_owned(),
        counter: counter.to_owned(),
    };
    let mut guard = cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = guard
        .0
        .entry(key)
        .or_insert_with(|| CachedCounter::new(category, counter));
    entry.snapshot(category, counter)
}

fn open_counter(category: &str, counter: &str) -> Option<(Query, PDH_HCOUNTER)> {
    let query = pdh::open()?;
    let handle = pdh::add_counter(query.0, category, counter, Some("*"))
        .or_else(|| pdh::add_counter(query.0, category, counter, None))?;
    Some((query, handle))
}

fn match_values(raw: &[RawItem], formatted: &[(String, f64, u32)]) -> Vec<f64> {
    let mut values = vec![0.0; raw.len()];
    let shared = raw.len().min(formatted.len());
    let mut index = 0;
    while index < shared && raw[index].name == formatted[index].0 {
        if pdh::valid_status(formatted[index].2) {
            values[index] = formatted[index].1;
        }
        index += 1;
    }
    if index == raw.len() {
        return values;
    }
    let mut by_name: HashMap<&str, Vec<f64>> = HashMap::new();
    for (name, value, status) in &formatted[index..] {
        by_name
            .entry(name.as_str())
            .or_default()
            .push(if pdh::valid_status(*status) {
                *value
            } else {
                0.0
            });
    }
    for (position, item) in raw.iter().enumerate().skip(index) {
        if let Some(list) = by_name.get_mut(item.name.as_str())
            && let Some(value) = list.pop()
        {
            values[position] = value;
        }
    }
    values
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateToolhelp32Snapshot and is closed once here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

type ProcessNames = Arc<HashMap<u32, String>>;
type ProcessNameCache = Mutex<(Option<Instant>, ProcessNames)>;

fn process_names() -> ProcessNames {
    static NAMES: OnceLock<ProcessNameCache> = OnceLock::new();
    let mut guard = NAMES
        .get_or_init(|| Mutex::new((None, Arc::new(HashMap::new()))))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let now = Instant::now();
    if guard
        .0
        .is_none_or(|last| now.duration_since(last) >= UPDATE_RATE)
    {
        guard.1 = Arc::new(snapshot_process_names());
        guard.0 = Some(now);
    }
    Arc::clone(&guard.1)
}

fn snapshot_process_names() -> HashMap<u32, String> {
    let mut names = HashMap::new();
    // SAFETY: TH32CS_SNAPPROCESS requests a snapshot of all running processes.
    let Ok(handle) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return names;
    };
    let handle = ProcessHandle(handle);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: handle is open and entry is a sized writable PROCESSENTRY32W.
    if unsafe { Process32FirstW(handle.0, &mut entry) }.is_err() {
        return names;
    }
    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|&value| value == 0)
            .unwrap_or(entry.szExeFile.len());
        let mut name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".exe") {
            name.truncate(name.len() - 4);
        }
        names.insert(entry.th32ProcessID, name);
        // SAFETY: handle is open and entry remains writable for the next record.
        if unsafe { Process32NextW(handle.0, &mut entry) }.is_err() {
            break;
        }
    }
    names
}

fn translate_pid(name: &mut String, names: &HashMap<u32, String>) -> bool {
    let Some(position) = name.find("pid_") else {
        return true;
    };
    let start = position + 4;
    let Some(relative_end) = name[start..].find('_') else {
        return true;
    };
    let end = start + relative_end;
    if end == start {
        return true;
    }
    let Ok(pid) = name[start..end].parse::<u32>() else {
        return true;
    };
    let Some(process) = names.get(&pid) else {
        return false;
    };
    if process.is_empty() {
        return false;
    }
    *name = process.clone();
    true
}

pub struct UsageMonitor {
    config: Config,
}

impl UsageMonitor {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let alias_raw = opts.get("alias").map(String::as_str).unwrap_or("");
        let alias = alias_raw.to_ascii_uppercase();
        if !matches!(
            alias.as_str(),
            "" | "CPU"
                | "RAM"
                | "RAMSHARED"
                | "IO"
                | "IOREAD"
                | "IOWRITE"
                | "GPU"
                | "VRAM"
                | "VRAMSHARED"
                | "NETDOWN"
                | "NETUP"
                | "CUSTOM"
        ) {
            crate::measure::invalid_enum(source, "Alias", alias_raw);
        }
        let mut category = String::new();
        let mut counter = String::new();
        let mut percent = false;
        let mut pid_to_name = false;
        let mut max_value = 0.0;
        match alias.as_str() {
            "CPU" => {
                category = "Process".into();
                counter = "% Processor Time".into();
                percent = true;
            }
            "RAM" => {
                category = "Process".into();
                counter = "Working Set - Private".into();
            }
            "RAMSHARED" => {
                category = "Process".into();
                counter = "Working Set".into();
            }
            "IO" => {
                category = "Process".into();
                counter = "IO Data Bytes/sec".into();
            }
            "IOREAD" => {
                category = "Process".into();
                counter = "IO Read Bytes/sec".into();
            }
            "IOWRITE" => {
                category = "Process".into();
                counter = "IO Write Bytes/sec".into();
            }
            "GPU" => {
                category = "GPU Engine".into();
                counter = "Utilization Percentage".into();
                pid_to_name = true;
                max_value = 100.0;
            }
            "VRAM" => {
                category = "GPU Process Memory".into();
                counter = "Dedicated Usage".into();
                pid_to_name = true;
            }
            "VRAMSHARED" => {
                category = "GPU Process Memory".into();
                counter = "Shared Usage".into();
                pid_to_name = true;
            }
            _ => {}
        }
        if let Some(value) = opts.get("category").filter(|value| !value.is_empty()) {
            category.clone_from(value);
        }
        if let Some(value) = opts.get("counter").filter(|value| !value.is_empty()) {
            counter.clone_from(value);
        }
        let index_raw = opts.get("index").map(String::as_str).unwrap_or("");
        let (index_type, index) = if index_raw.eq_ignore_ascii_case("SUM") {
            (IndexType::Sum, 0)
        } else if index_raw.eq_ignore_ascii_case("AVERAGE") {
            (IndexType::Average, -1)
        } else if index_raw.eq_ignore_ascii_case("COUNT") {
            (IndexType::Count, 0)
        } else {
            let index = index_raw.trim().parse::<i32>().unwrap_or(0);
            if index == 0 {
                (IndexType::Sum, 0)
            } else if index == -1 {
                (IndexType::Average, -1)
            } else {
                (IndexType::Instance, index)
            }
        };
        let name = opts.get("name").cloned().unwrap_or_default();
        let whitelist = opts.get("whitelist").cloned().unwrap_or_default();
        let (block_type, block_list) = if !whitelist.is_empty() {
            (BlockType::Whitelist, parse_block_list(&whitelist))
        } else {
            let blacklist = opts
                .get("blacklist")
                .cloned()
                .unwrap_or_else(|| "_Total|Idle".into());
            if blacklist.is_empty() {
                (BlockType::None, Vec::new())
            } else {
                (BlockType::Blacklist, parse_block_list(&blacklist))
            }
        };
        let mut percent = bool_option(opts, "percent", percent);
        if index_type == IndexType::Count && name.is_empty() {
            percent = false;
            max_value = 0.0;
        } else if percent {
            max_value = 100.0;
        }
        let max_value = if max_value == 0.0 { 1.0 } else { max_value };
        Ok(Self {
            config: Config {
                category,
                counter,
                name,
                index_type,
                index,
                raw_value: bool_option(opts, "rawvalue", false),
                percent,
                rollup: bool_option(opts, "rollup", true),
                block_type,
                block_list,
                pid_to_name: bool_option(opts, "pidtoname", pid_to_name),
                max_value,
            },
        })
    }

    pub fn read(&mut self) -> (f64, f64, Option<String>) {
        if self.config.category.is_empty() || self.config.counter.is_empty() {
            return (0.0, self.config.max_value, None);
        }
        let snapshot = get_snapshot(&self.config.category, &self.config.counter);
        let data = build_data(&snapshot, &self.config);
        let instance = select_instance(&data, &self.config);
        let mut value = instance.value;
        if self.config.raw_value {
            value = instance.raw_value as f64;
        } else if self.config.percent
            && let Some(total) = instance.total
        {
            if total != 0.0 {
                value = value / total * 100.0;
            }
            if value > 100.0 {
                value = 100.0;
            }
        }
        let text = if self.config.index_type != IndexType::Count
            && self.config.name.is_empty()
            && instance.value == 0.0
        {
            Some(String::new())
        } else {
            Some(instance.name)
        };
        (value, self.config.max_value, text)
    }
}

fn build_data(snapshot: &Snapshot, config: &Config) -> CounterData {
    let by_name = build_by_name(snapshot, config);
    let total = if !snapshot.has_values {
        Some(0.0)
    } else {
        by_name.get("_Total").map(|instance| instance.value)
    };
    let mut by_usage: Vec<CounterInstance> = by_name
        .values()
        .filter(|instance| allowed(&instance.name, config))
        .cloned()
        .collect();
    by_usage.sort_by(|left, right| {
        right
            .value
            .total_cmp(&left.value)
            .then_with(|| right.raw_value.cmp(&left.raw_value))
            .then_with(|| left.name.cmp(&right.name))
    });
    let sum: f64 = by_usage.iter().map(|instance| instance.value).sum();
    let average = if sum > 0.0 {
        sum / by_usage.len() as f64
    } else {
        0.0
    };
    CounterData {
        by_name,
        by_usage,
        sum,
        average,
        total,
    }
}

fn build_by_name(snapshot: &Snapshot, config: &Config) -> HashMap<String, CounterInstance> {
    let rollup_separator = if config.category.eq_ignore_ascii_case("Process V2") {
        ':'
    } else {
        '#'
    };
    let pid_names = config.pid_to_name.then(process_names);
    let mut by_name: HashMap<String, CounterInstance> = HashMap::new();
    let mut instance_counts: HashMap<String, u32> = HashMap::new();
    for (index, raw) in snapshot.raw.iter().enumerate() {
        let mut name = raw.name.clone();
        if !config.rollup {
            let count = instance_counts.entry(name.clone()).or_insert(0);
            if *count > 0 {
                name.push_str(&format!("#{count}"));
            }
            *count += 1;
        }
        if let Some(pid_names) = &pid_names
            && !translate_pid(&mut name, pid_names)
        {
            continue;
        }
        if config.rollup
            && let Some(position) = name.rfind(rollup_separator)
            && position > 0
        {
            name.truncate(position);
        }
        let value = snapshot.values.get(index).copied().unwrap_or(0.0);
        let raw_value = if pdh::valid_status(raw.status) {
            raw.raw_value
        } else {
            0
        };
        by_name
            .entry(name.clone())
            .and_modify(|instance| {
                instance.value += value;
                instance.raw_value = instance.raw_value.saturating_add(raw_value);
            })
            .or_insert(CounterInstance {
                name,
                value,
                raw_value,
                total: None,
            });
    }
    by_name
}

fn select_instance(data: &CounterData, config: &Config) -> CounterInstance {
    if !config.name.is_empty() {
        if let Some(found) = data.by_name.get(&config.name) {
            let mut instance = found.clone();
            instance.total = if config.name == "_Total" {
                Some(instance.value)
            } else {
                data.total
            };
            return instance;
        }
        return CounterInstance {
            name: config.name.clone(),
            ..Default::default()
        };
    }
    match config.index_type {
        IndexType::Sum => CounterInstance {
            name: "Total".into(),
            value: data.sum,
            total: data.total,
            ..Default::default()
        },
        IndexType::Average => CounterInstance {
            name: "Average".into(),
            value: data.average,
            total: data.total,
            ..Default::default()
        },
        IndexType::Count => CounterInstance {
            name: "Count".into(),
            value: data.by_usage.len() as f64,
            raw_value: data.by_usage.len() as i64,
            ..Default::default()
        },
        IndexType::Instance => {
            if config.index > 0 && (config.index as usize) <= data.by_usage.len() {
                let mut instance = data.by_usage[config.index as usize - 1].clone();
                instance.total = data.total;
                instance
            } else {
                CounterInstance::default()
            }
        }
    }
}

fn allowed(name: &str, config: &Config) -> bool {
    let listed = config.block_list.iter().any(|item| item == name);
    match config.block_type {
        BlockType::None => true,
        BlockType::Blacklist => !listed,
        BlockType::Whitelist => listed,
    }
}

fn bool_option(opts: &Options, key: &str, default: bool) -> bool {
    crate::section::enabled_or(opts, key, default)
}

fn parse_block_list(value: &str) -> Vec<String> {
    value
        .split('|')
        .map(|item| item.trim_matches([' ', '\t', '\r', '\n']).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            raw: vec![
                RawItem {
                    name: "_Total".into(),
                    raw_value: 35,
                    status: 0,
                },
                RawItem {
                    name: "Idle".into(),
                    raw_value: 100,
                    status: 0,
                },
                RawItem {
                    name: "chrome".into(),
                    raw_value: 10,
                    status: 0,
                },
                RawItem {
                    name: "chrome#1".into(),
                    raw_value: 20,
                    status: 0,
                },
                RawItem {
                    name: "chrome#2".into(),
                    raw_value: 5,
                    status: 0,
                },
            ],
            values: vec![35.0, 100.0, 10.0, 20.0, 5.0],
            has_values: true,
        }
    }

    #[test]
    fn usage_monitor_parses_aliases_overrides_and_index_forms() {
        let cpu = UsageMonitor::parse(
            &Options::from([("alias".into(), "CPU".into())]),
            "UsageMonitor",
        )
        .unwrap()
        .config;
        assert_eq!(cpu.category, "Process");
        assert_eq!(cpu.counter, "% Processor Time");
        assert!(cpu.percent);
        assert_eq!(cpu.max_value, 100.0);

        let gpu = UsageMonitor::parse(
            &Options::from([("alias".into(), "gpu".into())]),
            "UsageMonitor",
        )
        .unwrap()
        .config;
        assert_eq!(gpu.category, "GPU Engine");
        assert!(gpu.pid_to_name);
        assert_eq!(gpu.max_value, 100.0);

        let custom = UsageMonitor::parse(
            &Options::from([
                ("alias".into(), "CPU".into()),
                ("category".into(), "System".into()),
                ("counter".into(), "Processes".into()),
                ("index".into(), "Average".into()),
                ("whitelist".into(), "foo | bar".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap()
        .config;
        assert_eq!(custom.category, "System");
        assert_eq!(custom.counter, "Processes");
        assert_eq!(custom.index_type, IndexType::Average);
        assert_eq!(custom.index, -1);
        assert_eq!(custom.block_type, BlockType::Whitelist);
        assert_eq!(custom.block_list, ["foo", "bar"]);

        let count = UsageMonitor::parse(
            &Options::from([
                ("alias".into(), "CPU".into()),
                ("index".into(), "Count".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap()
        .config;
        assert_eq!(count.index_type, IndexType::Count);
        assert!(!count.percent);
        assert_eq!(count.max_value, 1.0);
    }

    #[test]
    fn invalid_alias_falls_back_to_custom_and_logs() {
        let monitor = UsageMonitor::parse(
            &Options::from([
                ("alias".into(), "Bogus".into()),
                ("category".into(), "System".into()),
                ("counter".into(), "Processes".into()),
            ]),
            "usage-monitor-fallback-test",
        )
        .unwrap();
        assert_eq!(monitor.config.category, "System");
        assert_eq!(monitor.config.counter, "Processes");
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "usage-monitor-fallback-test" && message == "Alias=Bogus is not valid"
                })
        );
    }

    #[test]
    fn usage_monitor_rolls_up_processes_and_applies_filters() {
        let config = UsageMonitor::parse(
            &Options::from([
                ("category".into(), "Process".into()),
                ("counter".into(), "% Processor Time".into()),
                ("index".into(), "1".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap()
        .config;
        let data = build_data(&snapshot(), &config);
        assert_eq!(data.sum, 35.0);
        assert_eq!(data.total, Some(35.0));
        assert_eq!(data.by_usage.len(), 1);
        let selected = select_instance(&data, &config);
        assert_eq!(selected.name, "chrome");
        assert_eq!(selected.value, 35.0);

        let mut separate = config.clone();
        separate.rollup = false;
        let data = build_data(&snapshot(), &separate);
        assert_eq!(data.by_usage.len(), 3);
        assert_eq!(data.by_usage[0].name, "chrome#1");
        assert_eq!(data.by_usage[0].value, 20.0);

        let whitelist = UsageMonitor::parse(
            &Options::from([
                ("category".into(), "Process".into()),
                ("counter".into(), "% Processor Time".into()),
                ("rollup".into(), "0".into()),
                ("whitelist".into(), "chrome#1".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap()
        .config;
        let data = build_data(&snapshot(), &whitelist);
        assert_eq!(data.by_usage.len(), 1);
        assert_eq!(data.by_usage[0].name, "chrome#1");
    }

    #[test]
    fn usage_monitor_applies_percent_and_raw_values() {
        let snapshot = Snapshot {
            raw: vec![
                RawItem {
                    name: "_Total".into(),
                    raw_value: 100,
                    status: 0,
                },
                RawItem {
                    name: "foo".into(),
                    raw_value: 25,
                    status: 0,
                },
            ],
            values: vec![100.0, 25.0],
            has_values: true,
        };
        let mut percent = UsageMonitor::parse(
            &Options::from([
                ("category".into(), "Process".into()),
                ("counter".into(), "% Processor Time".into()),
                ("name".into(), "foo".into()),
                ("percent".into(), "1".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap();
        percent.config.category = "Process".into();
        let data = build_data(&snapshot, &percent.config);
        let instance = select_instance(&data, &percent.config);
        assert_eq!(instance.value, 25.0);
        assert_eq!(instance.total, Some(100.0));

        let mut raw = percent.config.clone();
        raw.percent = false;
        raw.raw_value = true;
        let instance = select_instance(&data, &raw);
        assert_eq!(instance.raw_value, 25);
    }

    #[test]
    fn usage_monitor_translates_pid_instance_names() {
        let mut names = HashMap::from([(1234, "dwm".to_owned())]);
        let mut value = "pid_1234_0_0".to_owned();
        assert!(translate_pid(&mut value, &names));
        assert_eq!(value, "dwm");
        let mut missing = "pid_9999_0_0".to_owned();
        assert!(!translate_pid(&mut missing, &names));
        names.insert(7, String::new());
        let mut empty = "pid_7_0_0".to_owned();
        assert!(!translate_pid(&mut empty, &names));
    }

    #[test]
    fn usage_monitor_reads_system_and_process_counters() {
        let mut processes = UsageMonitor::parse(
            &Options::from([
                ("category".into(), "System".into()),
                ("counter".into(), "Processes".into()),
                ("index".into(), "0".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap();
        let (value, _, text) = processes.read();
        assert!(value > 0., "process count was {value}");
        assert_eq!(text.as_deref(), Some("Total"));

        let mut idle = UsageMonitor::parse(
            &Options::from([
                ("alias".into(), "CPU".into()),
                ("name".into(), "Idle".into()),
                ("percent".into(), "0".into()),
            ]),
            "UsageMonitor",
        )
        .unwrap();
        idle.read();
        std::thread::sleep(Duration::from_millis(1100));
        let (value, _, text) = idle.read();
        assert!(value > 0., "idle CPU value was {value}");
        assert_eq!(text.as_deref(), Some("Idle"));
    }
}
