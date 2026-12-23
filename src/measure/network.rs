mod adapter;
mod addresses;
use crate::{formula::number, ini::Options};
pub(super) use adapter::Adapter;
use anyhow::{Result, bail, ensure};
use std::{
    ptr::{self, NonNull},
    time::Instant,
};
use windows::Win32::NetworkManagement::{
    IpHelper::{
        FreeMibTable, GetBestInterface, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2,
        MIB_IF_TABLE2,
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
    interfaces: Vec<MIB_IF_ROW2>,
    addresses: std::cell::OnceCell<addresses::Addresses>,
}

fn wide(data: &[u16]) -> String {
    String::from_utf16_lossy(&data[..data.iter().position(|&v| v == 0).unwrap_or(data.len())])
}

impl Select {
    fn parse(value: &str) -> Self {
        match value {
            "0" => Self::All,
            s if s.eq_ignore_ascii_case("best") || s.is_empty() => Self::Best,
            s => s
                .parse()
                .map(Self::Index)
                .unwrap_or_else(|_| Self::Name(s.into())),
        }
    }
    fn matches(&self, row: &MIB_IF_ROW2, best: u32) -> bool {
        match self {
            Self::Best => row.InterfaceIndex == best,
            Self::Index(index) => row.InterfaceIndex == *index,
            Self::All => true,
            Self::Name(name) => {
                name.eq_ignore_ascii_case(&wide(&row.Alias))
                    || name.eq_ignore_ascii_case(&wide(&row.Description))
            }
        }
    }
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
    fn snapshot(slot: &mut Option<Self>) -> Result<&Self> {
        Ok(match slot {
            Some(traffic) => traffic,
            None => slot.insert(Self::load()?),
        })
    }

    fn load() -> Result<Self> {
        let mut raw = ptr::null_mut();
        let mut best = 0;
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
            let interfaces = rows.to_vec();
            GetBestInterface(0, &mut best);
            Ok(Self {
                when: Instant::now(),
                best,
                interfaces,
                addresses: Default::default(),
            })
        }
    }
}

impl Network {
    pub fn parse(opts: &Options, direction: Direction) -> Result<Self> {
        let interface = Select::parse(opts.get("interface").map_or("Best", String::as_str));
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
        let traffic = Traffic::snapshot(snapshot)?;
        let mut octets = 0u64;
        let mut bandwidth = 0u64;
        for row in &traffic.interfaces {
            if row.OperStatus != IfOperStatusUp || row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let fallback = matches!(self.interface, Select::Best) && traffic.best == 0;
            if !fallback && !self.interface.matches(row, traffic.best) {
                continue;
            }
            let combine = |rx: u64, tx: u64| match self.direction {
                Direction::In => rx,
                Direction::Out => tx,
                Direction::Total => rx.saturating_add(tx),
            };
            octets = octets.saturating_add(combine(row.InOctets, row.OutOctets));
            bandwidth =
                bandwidth.saturating_add(combine(row.ReceiveLinkSpeed, row.TransmitLinkSpeed));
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
                addresses: Default::default(),
                interfaces: vec![MIB_IF_ROW2 {
                    InterfaceIndex: 3,
                    OperStatus: IfOperStatusUp,
                    InOctets: bytes,
                    OutOctets: 1,
                    ReceiveLinkSpeed: 100,
                    TransmitLinkSpeed: 100,
                    ..Default::default()
                }],
            });
            assert_eq!(net.read(&mut sample)?, (expected, 1000.));
        }
        Ok(())
    }
}
