use crate::{formula::number, ini::Options};
use anyhow::{Result, bail, ensure};
use std::{
    ptr::{self, NonNull},
    time::Instant,
};
use windows::Win32::NetworkManagement::{
    IpHelper::{
        FreeMibTable, GetBestInterface, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
    },
    Ndis::IfOperStatusUp,
};

#[derive(Clone, Copy)]
pub enum Direction {
    In,
    Out,
    Total,
}

enum Select {
    Best,
    Index(u32),
    All,
    Name(String),
}

pub struct Network {
    direction: Direction,
    interface: Select,
    previous: Option<(Instant, u64)>,
    cumulative: bool,
    bits: bool,
    sum: u64,
    limit: Option<f64>,
}

pub struct Traffic {
    when: Instant,
    best: u32,
    interfaces: Vec<Interface>,
}

struct Interface {
    index: u32,
    alias: String,
    description: String,
    received: u64,
    sent: u64,
    rx_speed: u64,
    tx_speed: u64,
}

struct Table(NonNull<MIB_IF_TABLE2>);

impl Drop for Table {
    fn drop(&mut self) {
        // SAFETY: the table returned by GetIfTable2 is owned exclusively by this guard.
        unsafe {
            FreeMibTable(self.0.as_ptr().cast());
        }
    }
}

impl Traffic {
    fn load() -> Result<Self> {
        let mut raw = ptr::null_mut();
        let mut best = 0;
        let wide = |data: &[u16]| {
            String::from_utf16_lossy(
                &data[..data.iter().position(|&v| v == 0).unwrap_or(data.len())],
            )
        };
        // SAFETY: the system allocates NumEntries consecutive rows at Table.
        // The guard frees that buffer only after all selected fields have been copied.
        unsafe {
            GetIfTable2(&mut raw).ok()?;
            let Some(table) = NonNull::new(raw).map(Table) else {
                bail!("missing network interface table")
            };
            let source = table.0.as_ptr();
            let rows = std::slice::from_raw_parts(
                ptr::addr_of!((*source).Table)
                    .cast::<windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
                (*source).NumEntries as usize,
            );
            let interfaces = rows
                .iter()
                .filter(|r| r.OperStatus == IfOperStatusUp && r.Type != IF_TYPE_SOFTWARE_LOOPBACK)
                .map(|r| Interface {
                    index: r.InterfaceIndex,
                    alias: wide(&r.Alias),
                    description: wide(&r.Description),
                    received: r.InOctets,
                    sent: r.OutOctets,
                    rx_speed: r.ReceiveLinkSpeed,
                    tx_speed: r.TransmitLinkSpeed,
                })
                .collect();
            GetBestInterface(0, &mut best);
            Ok(Self {
                when: Instant::now(),
                best,
                interfaces,
            })
        }
    }
}

impl Network {
    pub fn parse(opts: &Options, direction: Direction) -> Result<Self> {
        let interface = match opts.get("interface").map(String::as_str).unwrap_or("Best") {
            "0" => Select::All,
            s if s.eq_ignore_ascii_case("best") => Select::Best,
            s => match s.parse() {
                Ok(index) => Select::Index(index),
                Err(_) => Select::Name(s.to_owned()),
            },
        };
        let key = match direction {
            Direction::In => "netinspeed",
            Direction::Out => "netoutspeed",
            Direction::Total => "nettotalspeed",
        };
        let limit = opts
            .get("maxvalue")
            .or_else(|| opts.get(key))
            .map(|v| number(v))
            .transpose()?;
        ensure!(limit.is_none_or(|n| n >= 0.), "negative network bandwidth");
        Ok(Self {
            direction,
            interface,
            previous: None,
            cumulative: opts.get("cumulative").is_some_and(|v| v == "1"),
            bits: opts.get("usebits").is_some_and(|v| v == "1"),
            sum: 0,
            limit,
        })
    }

    pub fn divisor(&self) -> f64 {
        if self.bits { 1. } else { 8. }
    }

    pub fn read(&mut self, snapshot: &mut Option<Traffic>) -> Result<(f64, f64)> {
        let traffic = if let Some(t) = snapshot {
            t
        } else {
            snapshot.insert(Traffic::load()?)
        };
        let mut octets = 0u64;
        let mut bandwidth = 0u64;
        for row in &traffic.interfaces {
            let selected = match &self.interface {
                Select::Best => row.index == traffic.best || traffic.best == 0,
                Select::Index(i) => row.index == *i,
                Select::All => true,
                Select::Name(s) => {
                    s.eq_ignore_ascii_case(&row.alias) || s.eq_ignore_ascii_case(&row.description)
                }
            };
            if !selected {
                continue;
            }
            let combine = |rx: u64, tx: u64| match self.direction {
                Direction::In => rx,
                Direction::Out => tx,
                Direction::Total => rx.saturating_add(tx),
            };
            octets = octets.saturating_add(combine(row.received, row.sent));
            bandwidth = bandwidth.saturating_add(combine(row.rx_speed, row.tx_speed));
        }
        let mut rate = 0.;
        if let Some((start, last)) = self.previous.replace((traffic.when, octets)) {
            let delta = octets.saturating_sub(last);
            self.sum = self.sum.saturating_add(delta);
            let seconds = traffic.when.saturating_duration_since(start).as_secs_f64();
            if seconds > 0. {
                rate = delta as f64 / seconds;
            }
        }
        let value = if self.cumulative {
            self.sum as f64
        } else {
            rate
        };
        let maximum = self.limit.unwrap_or(bandwidth as f64);
        Ok((value * 8. / self.divisor(), maximum / self.divisor()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rate_uses_counter_deltas_and_limits_specified_in_bits() -> Result<()> {
        let opts = Options::from([("netinspeed".into(), "8000".into())]);
        let mut net = Network::parse(&opts, Direction::In)?;
        let start = Instant::now();
        for (secs, bytes, expected) in [(0, 4000, 0.), (2, 5000, 500.), (3, 20, 0.)] {
            let mut sample = Some(Traffic {
                when: start + Duration::from_secs(secs),
                best: 3,
                interfaces: vec![Interface {
                    index: 3,
                    alias: String::new(),
                    description: String::new(),
                    received: bytes,
                    sent: 1,
                    rx_speed: 100,
                    tx_speed: 100,
                }],
            });
            assert_eq!(net.read(&mut sample)?, (expected, 1000.));
        }
        Ok(())
    }
}
