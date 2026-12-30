use crate::ini::Options;
use anyhow::Result;
use std::{mem::size_of, sync::Arc};
use windows::{
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::IpHelper::{
            ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH, IP_SUCCESS, Icmp6CreateFile, Icmp6SendEcho2,
            IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2,
        },
        Networking::WinSock::{
            ADDRINFOW, AF_INET, AF_INET6, FreeAddrInfoW, GetAddrInfoW, SOCKADDR, SOCKADDR_IN,
            SOCKADDR_IN6, WSACleanup, WSADATA, WSAStartup,
        },
    },
    core::PCWSTR,
};

pub struct PingJob {
    destination: String,
    timeout: u32,
    timeout_value: f64,
}

pub struct PingResult {
    pub value: f64,
    pub finish: bool,
}

pub struct Ping {
    destination: String,
    timeout: u32,
    timeout_value: f64,
    interval: u32,
    remaining: u32,
    pub(super) value: f64,
    job: Option<Arc<PingJob>>,
}

impl Ping {
    pub fn parse(opts: &Options) -> Result<Self> {
        let destination = opts
            .get("destaddress")
            .map_or("", String::as_str)
            .to_owned();
        let interval = opts
            .get("updaterate")
            .map_or(32, |s| super::string::read_uint(s, 32))
            .max(1);
        let timeout = opts
            .get("timeout")
            .map_or(30000, |s| super::string::read_uint(s, 30000));
        let timeout_value = opts
            .get("timeoutvalue")
            .map_or(30000., |s| super::string::read_float(s, 30000.));
        Ok(Self {
            destination,
            timeout,
            timeout_value,
            interval,
            remaining: 0,
            value: 0.,
            job: None,
        })
    }

    pub fn tick(&mut self) {
        if self.job.is_some() {
            return;
        }
        if self.remaining == 0 {
            self.job = Some(Arc::new(PingJob {
                destination: self.destination.clone(),
                timeout: self.timeout,
                timeout_value: self.timeout_value,
            }));
            self.remaining = self.interval - 1;
        } else {
            self.remaining -= 1;
        }
    }

    pub fn job(&self) -> Option<Arc<PingJob>> {
        self.job.clone()
    }

    pub fn owns(&self, job: &Arc<PingJob>) -> bool {
        self.job
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, job))
    }

    pub fn receive(&mut self, job: &Arc<PingJob>, result: PingResult) -> Option<bool> {
        if !self.owns(job) {
            return None;
        }
        self.job = None;
        self.value = result.value;
        Some(result.finish)
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.value = previous.value;
        self.remaining = previous.remaining.min(self.interval);
    }
}

impl PingJob {
    pub fn run(&self) -> PingResult {
        if self.destination.is_empty() {
            return PingResult {
                value: self.timeout_value,
                finish: false,
            };
        }
        match echo(&self.destination, self.timeout) {
            Some(Some(round_trip)) => PingResult {
                value: f64::from(round_trip),
                finish: true,
            },
            Some(None) => PingResult {
                value: self.timeout_value,
                finish: true,
            },
            None => PingResult {
                value: self.timeout_value,
                finish: false,
            },
        }
    }
}

struct Wsa;

impl Drop for Wsa {
    fn drop(&mut self) {
        // SAFETY: Wsa is only constructed after a successful WSAStartup call.
        unsafe {
            WSACleanup();
        }
    }
}

struct Addresses(*mut ADDRINFOW);

impl Drop for Addresses {
    fn drop(&mut self) {
        // SAFETY: the list came from GetAddrInfoW and is not used after this drop.
        unsafe { FreeAddrInfoW(Some(self.0)) };
    }
}

struct IcmpHandle(HANDLE);

impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from IcmpCreateFile or Icmp6CreateFile.
        unsafe {
            let _ = IcmpCloseHandle(self.0);
        }
    }
}

fn echo(destination: &str, timeout: u32) -> Option<Option<u32>> {
    let mut wsa = WSADATA::default();
    // SAFETY: wsa is a writable WSADATA for the duration of the call.
    if unsafe { WSAStartup(0x0101, &mut wsa) } != 0 {
        return None;
    }
    let _wsa = Wsa;
    let destination: Vec<u16> = destination.encode_utf16().chain([0]).collect();
    let mut addresses: *mut ADDRINFOW = std::ptr::null_mut();
    // SAFETY: destination is NUL-terminated and addresses is a valid output pointer.
    let resolved = unsafe {
        GetAddrInfoW(
            PCWSTR(destination.as_ptr()),
            PCWSTR::null(),
            None,
            &mut addresses,
        )
    };
    if resolved != 0 || addresses.is_null() {
        return None;
    }
    let _addresses = Addresses(addresses);
    let mut current = addresses;
    let mut target: Option<*mut SOCKADDR> = None;
    let mut ipv6 = false;
    // SAFETY: GetAddrInfoW returned a null-terminated linked list of ADDRINFOW entries.
    unsafe {
        while !current.is_null() {
            let entry = &*current;
            if entry.ai_family == i32::from(AF_INET.0) || entry.ai_family == i32::from(AF_INET6.0) {
                target = Some(entry.ai_addr);
                ipv6 = entry.ai_family == i32::from(AF_INET6.0);
                break;
            }
            current = entry.ai_next;
        }
    }
    let target = target?;
    if ipv6 {
        echo_ipv6(target, timeout)
    } else {
        echo_ipv4(target, timeout)
    }
}

fn echo_ipv4(target: *mut SOCKADDR, timeout: u32) -> Option<Option<u32>> {
    let handle = IcmpHandle(unsafe { IcmpCreateFile() }.ok()?);
    // SAFETY: target points to a SOCKADDR_IN from the resolved address list.
    let address = unsafe { (*(target as *const SOCKADDR_IN)).sin_addr.S_un.S_addr };
    let mut buffer = vec![0u64; (size_of::<ICMP_ECHO_REPLY>() + 32).div_ceil(8)];
    let reply_size = u32::try_from(buffer.len() * size_of::<u64>()).ok()?;
    // SAFETY: handle is open and buffer is a writable, aligned reply buffer of reply_size bytes.
    let count = unsafe {
        IcmpSendEcho2(
            handle.0,
            None,
            None,
            None,
            address,
            std::ptr::null(),
            0,
            None,
            buffer.as_mut_ptr().cast(),
            reply_size,
            timeout,
        )
    };
    if count == 0 {
        return Some(None);
    }
    // SAFETY: count > 0 means buffer holds an initialized ICMP_ECHO_REPLY.
    let reply = unsafe { (buffer.as_ptr() as *const ICMP_ECHO_REPLY).read() };
    Some((reply.Status == IP_SUCCESS).then_some(reply.RoundTripTime))
}

fn echo_ipv6(target: *mut SOCKADDR, timeout: u32) -> Option<Option<u32>> {
    let handle = IcmpHandle(unsafe { Icmp6CreateFile() }.ok()?);
    // SAFETY: target points to a SOCKADDR_IN6 from the resolved address list.
    let destination = unsafe { (target as *const SOCKADDR_IN6).read() };
    let source = SOCKADDR_IN6 {
        sin6_family: AF_INET6,
        ..Default::default()
    };
    let mut buffer = vec![0u64; (size_of::<ICMPV6_ECHO_REPLY_LH>() + 32).div_ceil(8)];
    let reply_size = u32::try_from(buffer.len() * size_of::<u64>()).ok()?;
    // SAFETY: handle is open and buffer is a writable, aligned reply buffer of reply_size bytes.
    let count = unsafe {
        Icmp6SendEcho2(
            handle.0,
            None,
            None,
            None,
            &source,
            &destination,
            std::ptr::null(),
            0,
            None,
            buffer.as_mut_ptr().cast(),
            reply_size,
            timeout,
        )
    };
    if count == 0 {
        return Some(None);
    }
    // SAFETY: count > 0 means buffer holds an initialized ICMPV6_ECHO_REPLY_LH.
    let reply = unsafe { (buffer.as_ptr() as *const ICMPV6_ECHO_REPLY_LH).read() };
    Some((reply.Status == IP_SUCCESS).then_some(reply.RoundTripTime))
}
