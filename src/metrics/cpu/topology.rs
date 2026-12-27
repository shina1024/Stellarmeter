use super::{Times, split_records};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::offset_of,
};
use windows::Win32::System::SystemInformation::{
    GROUP_AFFINITY, LOGICAL_PROCESSOR_RELATIONSHIP, PROCESSOR_RELATIONSHIP, RelationNumaNode,
    RelationNumaNodeEx, RelationProcessorCore, RelationProcessorPackage,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};

pub(crate) enum CpuInfo {
    Packages,
    Groups,
    Nodes,
    Physical,
    Logical,
    Map,
    Threads,
    Average,
}

impl CpuInfo {
    pub fn parse(kind: &str) -> Option<Self> {
        Some(match kind {
            "cpuprocessors" => Self::Packages,
            "cpugroups" => Self::Groups,
            "cpunumanodes" => Self::Nodes,
            "cpuphysicalcores" => Self::Physical,
            "cpulogicalcores" => Self::Logical,
            "cpulogicalcoremap" => Self::Map,
            "cputhreadspercore" => Self::Threads,
            "threadspercore" => Self::Average,
            _ => return None,
        })
    }

    pub fn read(&self, times: &mut Times, text: &mut Option<String>) -> Result<f64> {
        if times.topology.is_none() {
            times.topology = Some(super::topology()?);
        }
        let cpu = times.topology.as_ref().unwrap();
        let logical = cpu.map.len() as f64;
        Ok(match self {
            Self::Packages => cpu.packages as f64,
            Self::Groups => cpu.groups as f64,
            Self::Nodes => cpu.nodes as f64,
            Self::Physical => cpu.physical as f64 / cpu.packages as f64,
            Self::Logical => logical / cpu.packages as f64,
            Self::Threads => cpu.threads as f64,
            Self::Average => logical / cpu.physical as f64,
            Self::Map => {
                *text = Some(
                    cpu.map
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                );
                logical
            }
        })
    }
}

pub(super) struct Topology {
    packages: usize,
    groups: usize,
    nodes: usize,
    physical: usize,
    threads: i32,
    map: Vec<usize>,
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N]> {
    Ok(bytes
        .get(offset..offset + N)
        .context("truncated processor topology")?
        .try_into()?)
}

impl Topology {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let mut packages = 0;
        let mut nodes = BTreeSet::new();
        let mut groups = BTreeSet::new();
        let mut physical = 0;
        let mut threads = 0;
        let mut map = BTreeMap::new();
        for record in split_records(bytes)? {
            let kind = LOGICAL_PROCESSOR_RELATIONSHIP(i32::from_ne_bytes(field(record, 0)?));
            let body = &record[offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous)..];
            if kind == RelationProcessorPackage {
                packages += 1;
            } else if kind == RelationNumaNode || kind == RelationNumaNodeEx {
                nodes.insert(u32::from_ne_bytes(field(body, 0)?));
            } else if kind == RelationProcessorCore {
                let count = u16::from_ne_bytes(field(
                    body,
                    offset_of!(PROCESSOR_RELATIONSHIP, GroupCount),
                )?);
                let mut width = 0;
                for i in 0..usize::from(count) {
                    let offset = offset_of!(PROCESSOR_RELATIONSHIP, GroupMask)
                        + i * size_of::<GROUP_AFFINITY>();
                    let group = u16::from_ne_bytes(field(
                        body,
                        offset + offset_of!(GROUP_AFFINITY, Group),
                    )?);
                    let mut mask = usize::from_ne_bytes(field(body, offset)?);
                    groups.insert(group);
                    while mask != 0 {
                        let id = (group, mask.trailing_zeros());
                        ensure!(
                            map.insert(id, physical).is_none(),
                            "duplicate logical processor"
                        );
                        mask &= mask - 1;
                        width += 1;
                    }
                }
                ensure!(width > 0, "empty processor core");
                threads = if physical == 0 || threads == width {
                    width
                } else {
                    -1
                };
                physical += 1;
            }
        }
        ensure!(
            physical > 0 && packages > 0,
            "missing processor cores or packages"
        );
        Ok(Self {
            packages,
            groups: groups.len(),
            nodes: nodes.len().max(packages),
            physical,
            threads,
            map: map.into_values().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: LOGICAL_PROCESSOR_RELATIONSHIP, group: u16, mask: usize) -> Vec<u8> {
        let base = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
        let count = base + offset_of!(PROCESSOR_RELATIONSHIP, GroupCount);
        let affinity = base + offset_of!(PROCESSOR_RELATIONSHIP, GroupMask);
        let id = affinity + offset_of!(GROUP_AFFINITY, Group);
        let size = affinity + size_of::<GROUP_AFFINITY>();
        let mut record = vec![0; size];
        record[0..4].copy_from_slice(&kind.0.to_ne_bytes());
        record[4..8].copy_from_slice(&(size as u32).to_ne_bytes());
        record[count..count + 2].copy_from_slice(&1u16.to_ne_bytes());
        record[affinity..affinity + size_of::<usize>()].copy_from_slice(&mask.to_ne_bytes());
        record[id..id + 2].copy_from_slice(&group.to_ne_bytes());
        record
    }

    #[test]
    fn mixed_thread_counts_follow_logical_processor_order_across_groups() -> Result<()> {
        let mut bytes = [
            record(RelationProcessorPackage, 0, 7),
            record(RelationProcessorCore, 0, 5),
            record(RelationProcessorCore, 0, 2),
            record(RelationProcessorPackage, 1, 7),
            record(RelationProcessorCore, 1, 3),
            record(RelationProcessorCore, 1, 4),
        ]
        .concat();
        let mut sample = Times {
            topology: Some(Topology::parse(&bytes)?),
            ..Default::default()
        };
        let mut text = None;
        assert_eq!(CpuInfo::Map.read(&mut sample, &mut text)?, 6.);
        assert_eq!(text.as_deref(), Some("0,1,0,2,2,3"));
        for (kind, value) in [
            (CpuInfo::Average, 1.5),
            (CpuInfo::Threads, -1.),
            (CpuInfo::Logical, 3.),
            (CpuInfo::Physical, 2.),
            (CpuInfo::Groups, 2.),
            (CpuInfo::Nodes, 2.),
            (CpuInfo::Packages, 2.),
        ] {
            assert_eq!(kind.read(&mut sample, &mut None)?, value);
        }
        bytes.extend(record(RelationProcessorCore, 0, 1));
        assert!(Topology::parse(&bytes).is_err());
        Ok(())
    }
}
