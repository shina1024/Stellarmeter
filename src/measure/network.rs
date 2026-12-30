mod adapter;
mod addresses;
use crate::ini::{self, Options};
pub(super) use adapter::Adapter;
use anyhow::{Context, Result, bail};
use chrono::Utc;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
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
    limit: Option<f64>,
    observed_max: f64,
}

#[derive(Default)]
struct Stats {
    loaded: bool,
    since: String,
    order: Vec<u32>,
    previous: HashMap<u32, (u64, u64)>,
    totals: Totals,
    last_write: Option<Instant>,
}

static STATS: LazyLock<Mutex<Stats>> = LazyLock::new(|| Mutex::new(Stats::default()));
const SAVE_INTERVAL: Duration = Duration::from_secs(120);
type Totals = HashMap<u32, (u64, u64)>;

fn now() -> String {
    Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[cfg(not(test))]
fn stats_path() -> Option<PathBuf> {
    crate::config::settings().map(|dir| dir.join("Rainmeter.stats"))
}

#[cfg(test)]
fn stats_path() -> Option<PathBuf> {
    None
}

fn parse_u64(value: &str) -> Option<u64> {
    let value = value.trim();
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()
    } else {
        value.parse().ok()
    }
}

fn legacy_counter(values: &Options, direction: &str, slot: usize) -> u64 {
    let high = parse_u64(
        values
            .get(&format!("netstats{direction}high{slot}"))
            .map_or("", String::as_str),
    )
    .unwrap_or(0) as u32;
    let low = parse_u64(
        values
            .get(&format!("netstats{direction}low{slot}"))
            .map_or("", String::as_str),
    )
    .unwrap_or(0) as u32;
    (u64::from(high) << 32) | u64::from(low)
}

fn read_stats_file(path: &Path, order: &[u32]) -> Option<(String, Totals)> {
    let sections = ini::load_sections(path)?;
    let (_, values) = sections
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("statistics"))?;
    let count = values
        .get("count")
        .or_else(|| values.get("netstatscount"))
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(order.len());
    let mut totals = HashMap::new();
    for (offset, interface) in order.iter().take(count).enumerate() {
        let slot = offset + 1;
        let incoming = values
            .get(&format!("in{slot}"))
            .and_then(|value| parse_u64(value))
            .unwrap_or_else(|| legacy_counter(&values, "in", slot));
        let outgoing = values
            .get(&format!("out{slot}"))
            .and_then(|value| parse_u64(value))
            .unwrap_or_else(|| legacy_counter(&values, "out", slot));
        if incoming != 0 || outgoing != 0 {
            totals.insert(*interface, (incoming, outgoing));
        }
    }
    let since = values.get("since").cloned().unwrap_or_default();
    Some((since, totals))
}

fn write_stats_file(path: &Path, since: &str, order: &[u32], totals: &Totals) -> Result<()> {
    let mut output = format!("[Statistics]\r\nSince={since}\r\nCount={}\r\n", order.len());
    for (offset, interface) in order.iter().enumerate() {
        let slot = offset + 1;
        if let Some((incoming, outgoing)) = totals.get(interface) {
            if *incoming != 0 {
                output.push_str(&format!("In{slot}={incoming}\r\n"));
            }
            if *outgoing != 0 {
                output.push_str(&format!("Out{slot}={outgoing}\r\n"));
            }
        }
    }
    fs::create_dir_all(path.parent().context("missing network stats directory")?)?;
    crate::persist::replace(path, output.as_bytes())?;
    Ok(())
}

fn save(stats: &Stats) {
    let Some(path) = stats_path() else {
        return;
    };
    if let Err(error) = write_stats_file(&path, &stats.since, &stats.order, &stats.totals) {
        eprintln!("Network stats: {error:#}");
    }
}

pub fn save_stats() {
    let stats = STATS.lock().unwrap_or_else(|error| error.into_inner());
    if stats.loaded {
        save(&stats);
    }
}

pub fn reset_stats() {
    let mut stats = STATS.lock().unwrap_or_else(|error| error.into_inner());
    stats.loaded = true;
    stats.since = now();
    stats.totals.clear();
    stats.order.clear();
    stats.last_write = Some(Instant::now());
    save(&stats);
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
        if !value.is_empty() && !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return if value.eq_ignore_ascii_case("best") {
                Self::Best
            } else {
                Self::Name(value.into())
            };
        }
        match super::string::read_uint(value, 0) {
            0 => Self::All,
            index => Self::Index(index),
        }
    }

    fn parse_adapter(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Self::Best;
        };
        if !value.is_empty() && !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return if value.eq_ignore_ascii_case("best") {
                Self::Best
            } else {
                Self::Name(value.into())
            };
        }
        match super::string::read_int(value, 0) {
            data if data <= 0 => Self::Best,
            data => Self::Index(data as u32),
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
        let settings = crate::config::GlobalSettings::load();
        Self::parse_with_global(
            opts,
            direction,
            settings.net_in_speed,
            settings.net_out_speed,
        )
    }

    fn parse_with_global(
        opts: &Options,
        direction: Direction,
        global_in: f64,
        global_out: f64,
    ) -> Result<Self> {
        let interface = Select::parse(opts.get("interface").map_or("Best", String::as_str));
        let key = match direction {
            Direction::In => "netinspeed",
            Direction::Out => "netoutspeed",
            Direction::Total => "nettotalspeed",
        };
        let max = opts
            .get("maxvalue")
            .map_or(-1., |value| super::string::read_float(value, -1.));
        let limit = if max == -1. {
            let speed = opts
                .get(key)
                .map_or(-1., |value| super::string::read_float(value, -1.));
            if speed == -1. {
                match direction {
                    Direction::In => global_in,
                    Direction::Out => global_out,
                    Direction::Total => global_in + global_out,
                }
            } else {
                speed
            }
        } else {
            max
        };
        Ok(Self {
            direction,
            interface,
            previous: None,
            cumulative: crate::section::enabled(opts, "cumulative"),
            bits: crate::section::enabled(opts, "usebits"),
            limit: Some(limit),
            observed_max: 1.,
        })
    }

    pub fn divisor(&self) -> f64 {
        if self.bits { 1. } else { 8. }
    }

    pub fn auto_max(&self) -> bool {
        self.limit == Some(0.)
    }

    pub fn observe(&mut self, value: f64) -> f64 {
        self.observed_max = self.observed_max.max(value);
        self.observed_max
    }

    pub fn read(&mut self, snapshot: &mut Option<Traffic>) -> Result<(f64, f64)> {
        let traffic = Traffic::snapshot(snapshot)?;
        let combine = |rx: u64, tx: u64| match self.direction {
            Direction::In => rx,
            Direction::Out => tx,
            Direction::Total => rx.saturating_add(tx),
        };
        let cumulative = if self.cumulative {
            let mut stats = STATS.lock().unwrap_or_else(|error| error.into_inner());
            if !stats.loaded {
                stats.loaded = true;
                stats.since = now();
                stats.last_write = Some(Instant::now());
                if let Some(path) = stats_path() {
                    let order: Vec<u32> = traffic
                        .interfaces
                        .iter()
                        .map(|row| row.InterfaceIndex)
                        .collect();
                    if let Some((since, totals)) = read_stats_file(&path, &order) {
                        if !since.is_empty() {
                            stats.since = since;
                        }
                        stats.totals = totals;
                    }
                }
            }
            stats.order = traffic
                .interfaces
                .iter()
                .map(|row| row.InterfaceIndex)
                .collect();
            for row in &traffic.interfaces {
                let current = (row.InOctets, row.OutOctets);
                let previous = stats.previous.insert(row.InterfaceIndex, current);
                let totals = stats.totals.entry(row.InterfaceIndex).or_default();
                if let Some(previous) = previous {
                    totals.0 = totals
                        .0
                        .saturating_add(current.0.saturating_sub(previous.0));
                    totals.1 = totals
                        .1
                        .saturating_add(current.1.saturating_sub(previous.1));
                }
            }
            let mut total = 0u64;
            for row in &traffic.interfaces {
                if !self.selected(row, traffic.best) {
                    continue;
                }
                if let Some((incoming, outgoing)) = stats.totals.get(&row.InterfaceIndex) {
                    total = total.saturating_add(combine(*incoming, *outgoing));
                }
            }
            if stats
                .last_write
                .is_none_or(|last| last.elapsed() >= SAVE_INTERVAL)
            {
                save(&stats);
                stats.last_write = Some(Instant::now());
            }
            total
        } else {
            0
        };
        let mut octets = 0u64;
        let mut bandwidth = 0u64;
        for row in &traffic.interfaces {
            if !self.selected(row, traffic.best) {
                continue;
            }
            octets = octets.saturating_add(combine(row.InOctets, row.OutOctets));
            bandwidth =
                bandwidth.saturating_add(combine(row.ReceiveLinkSpeed, row.TransmitLinkSpeed));
        }
        let mut rate = 0.;
        if let Some((start, last)) = self.previous.replace((traffic.when, octets)) {
            let delta = octets.saturating_sub(last);
            let seconds = traffic.when.saturating_duration_since(start).as_secs_f64();
            if seconds > 0. {
                rate = delta as f64 / seconds;
            }
        }
        let value = if self.cumulative {
            cumulative as f64
        } else {
            rate
        };
        let maximum = match self.limit {
            Some(0.0) => self.observed_max,
            Some(limit) => limit / self.divisor(),
            None => bandwidth as f64 / self.divisor(),
        };
        Ok((value * 8. / self.divisor(), maximum))
    }

    fn selected(&self, row: &MIB_IF_ROW2, best: u32) -> bool {
        if row.OperStatus != IfOperStatusUp || row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
            return false;
        }
        let fallback = matches!(self.interface, Select::Best) && best == 0;
        fallback || self.interface.matches(row, best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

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

    #[test]
    fn global_speeds_fill_missing_measure_limits() -> Result<()> {
        let opts = Options::new();
        assert_eq!(
            Network::parse_with_global(&opts, Direction::In, 8000.0, 1200.0)?.limit,
            Some(8000.0)
        );
        assert_eq!(
            Network::parse_with_global(&opts, Direction::Out, 8000.0, 1200.0)?.limit,
            Some(1200.0)
        );
        assert_eq!(
            Network::parse_with_global(&opts, Direction::Total, 8000.0, 1200.0)?.limit,
            Some(9200.0)
        );

        let per_measure = Options::from([("netinspeed".into(), "4000".into())]);
        assert_eq!(
            Network::parse_with_global(&per_measure, Direction::In, 8000.0, 1200.0)?.limit,
            Some(4000.0)
        );
        let max_value = Options::from([
            ("maxvalue".into(), "2000".into()),
            ("netinspeed".into(), "4000".into()),
        ]);
        assert_eq!(
            Network::parse_with_global(&max_value, Direction::In, 8000.0, 1200.0)?.limit,
            Some(2000.0)
        );
        let sentinel = Options::from([
            ("maxvalue".into(), "-1".into()),
            ("netinspeed".into(), "-1".into()),
        ]);
        assert_eq!(
            Network::parse_with_global(&sentinel, Direction::In, 8000.0, 1200.0)?.limit,
            Some(8000.0)
        );
        let invalid = Options::from([("maxvalue".into(), "abc".into())]);
        assert_eq!(
            Network::parse_with_global(&invalid, Direction::In, 8000.0, 1200.0)?.limit,
            Some(0.0)
        );
        let overflow = Options::from([("maxvalue".into(), "1e400".into())]);
        assert_eq!(
            Network::parse_with_global(&overflow, Direction::In, 8000.0, 1200.0)?.limit,
            Some(8000.0)
        );
        let negative = Options::from([("maxvalue".into(), "-2".into())]);
        assert_eq!(
            Network::parse_with_global(&negative, Direction::In, 8000.0, 1200.0)?.limit,
            Some(-2.0)
        );
        let invalid_speed = Options::from([("netinspeed".into(), "abc".into())]);
        assert_eq!(
            Network::parse_with_global(&invalid_speed, Direction::In, 8000.0, 1200.0)?.limit,
            Some(0.0)
        );
        Ok(())
    }

    #[test]
    fn zero_bandwidth_limit_uses_rainmeters_one_unit_maximum() -> Result<()> {
        let mut net = Network::parse_with_global(&Options::new(), Direction::In, 0.0, 0.0)?;
        let start = Instant::now();
        let mut sample = Some(Traffic {
            when: start,
            best: 3,
            addresses: Default::default(),
            interfaces: vec![MIB_IF_ROW2 {
                InterfaceIndex: 3,
                OperStatus: IfOperStatusUp,
                InOctets: 10,
                OutOctets: 1,
                ReceiveLinkSpeed: 1000,
                TransmitLinkSpeed: 1000,
                ..Default::default()
            }],
        });
        assert_eq!(net.read(&mut sample)?.1, 1.0);
        assert_eq!(net.observe(0.5), 1.0);
        assert_eq!(net.observe(12.0), 12.0);
        assert_eq!(net.observe(3.0), 12.0);
        Ok(())
    }

    #[test]
    fn cumulative_stats_are_shared_and_reset_globally() -> Result<()> {
        reset_stats();
        let opts = Options::from([
            ("cumulative".into(), "1".into()),
            ("netinspeed".into(), "8000".into()),
        ]);
        let mut first = Network::parse(&opts, Direction::In)?;
        let mut second = Network::parse(&opts, Direction::In)?;
        let start = Instant::now();
        let sample = |secs, bytes| {
            Some(Traffic {
                when: start + Duration::from_secs(secs),
                best: 99001,
                addresses: Default::default(),
                interfaces: vec![MIB_IF_ROW2 {
                    InterfaceIndex: 99001,
                    OperStatus: IfOperStatusUp,
                    InOctets: bytes,
                    OutOctets: 0,
                    ReceiveLinkSpeed: 100,
                    TransmitLinkSpeed: 100,
                    ..Default::default()
                }],
            })
        };
        assert_eq!(first.read(&mut sample(0, 1000))?, (0., 1000.));
        let mut traffic = sample(1, 1600);
        assert_eq!(first.read(&mut traffic)?, (600., 1000.));
        assert_eq!(second.read(&mut traffic)?, (600., 1000.));

        reset_stats();
        let mut traffic = sample(2, 1900);
        assert_eq!(first.read(&mut traffic)?, (300., 1000.));
        assert_eq!(second.read(&mut traffic)?, (300., 1000.));
        Ok(())
    }

    #[test]
    fn stats_file_round_trips_and_maps_interfaces_by_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Rainmeter.stats");
        let order = [7, 3];
        let totals = HashMap::from([(7, (12, 0)), (3, (0, 78))]);
        write_stats_file(&path, "2026-12-24 01:02:03", &order, &totals)?;

        let text = fs::read_to_string(&path)?;
        assert!(text.contains("Since=2026-12-24 01:02:03\r\n"));
        assert!(text.contains("Count=2\r\n"));
        assert!(text.contains("In1=12\r\n"));
        assert!(text.contains("Out2=78\r\n"));
        assert!(!text.contains("Out1="));
        assert!(!text.contains("In2="));

        let (since, loaded) = read_stats_file(&path, &order).context("missing stats")?;
        assert_eq!(since, "2026-12-24 01:02:03");
        assert_eq!(loaded.get(&7), Some(&(12, 0)));
        assert_eq!(loaded.get(&3), Some(&(0, 78)));

        write_stats_file(&path, "2026-12-24 04:05:06", &[], &HashMap::new())?;
        let text = fs::read_to_string(&path)?;
        assert!(text.contains("Count=0\r\n"));
        assert!(!text.contains("In1="));
        Ok(())
    }

    #[test]
    fn stats_file_reads_legacy_high_and_low_counters() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Rainmeter.stats");
        fs::write(
            &path,
            "[Statistics]\r\nSince=2020-01-02 03:04:05\r\nNetStatsCount=1\r\n\
             NetStatsInHigh1=1\r\nNetStatsInLow1=5\r\n\
             NetStatsOutHigh1=2\r\nNetStatsOutLow1=7\r\n",
        )?;

        let (since, loaded) = read_stats_file(&path, &[42]).context("missing stats")?;
        assert_eq!(since, "2020-01-02 03:04:05");
        assert_eq!(loaded.get(&42), Some(&((1u64 << 32) | 5, (2u64 << 32) | 7)));
        Ok(())
    }
}
