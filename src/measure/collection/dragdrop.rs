use super::{MeasureUpdate, Measures, Source};
use crate::measure::{DragDropAction, dragdrop::FileInfo};
use anyhow::Result;
use std::path::PathBuf;
use windows::Win32::System::Ole::{
    DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};

impl Measures {
    pub fn dragdrop_effect(
        &self,
        local: [f32; 2],
        skin: [f32; 2],
        layers: &[(String, [f32; 4])],
    ) -> Result<u32> {
        let mut effect = DROPEFFECT_NONE.0;
        for (section, measure) in &self.entries {
            if section.enabled("disabled") {
                continue;
            }
            if let Source::DragDrop(dragdrop) = &measure.source
                && dragdrop.contains(local, &self.values, skin, layers)?
            {
                effect = merge_drop_effect(effect, dragdrop.drop_effect());
            }
        }
        Ok(effect)
    }

    pub fn has_dragdrop_measure(&self) -> bool {
        self.entries
            .iter()
            .any(|(_, measure)| matches!(measure.source, Source::DragDrop(_)))
    }

    pub fn dragdrop_move(
        &mut self,
        paths: &[PathBuf],
        local: [f32; 2],
        screen: [i32; 2],
        enter_only: bool,
        skin: [f32; 2],
        layers: &[(String, [f32; 4])],
    ) -> Result<Vec<DragDropAction>> {
        let covered = self.dragdrop_effect(local, skin, layers)? != DROPEFFECT_NONE.0;
        let mut actions = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("disabled") {
                continue;
            }
            let Source::DragDrop(dragdrop) = &mut measure.source else {
                continue;
            };
            if !covered {
                if !enter_only && dragdrop.active() {
                    dragdrop.set_active(false);
                    dragdrop.push_actions(
                        &section.name,
                        dragdrop.on_leave(),
                        paths,
                        [i32::MIN, i32::MIN],
                        &mut actions,
                    );
                }
                continue;
            }
            let inside = dragdrop.contains(local, &self.values, skin, layers)?;
            if enter_only {
                if inside && !dragdrop.active() {
                    dragdrop.set_active(true);
                    dragdrop.push_actions(
                        &section.name,
                        dragdrop.on_enter(),
                        paths,
                        screen,
                        &mut actions,
                    );
                }
            } else if !inside {
                if dragdrop.active() {
                    dragdrop.set_active(false);
                    dragdrop.push_actions(
                        &section.name,
                        dragdrop.on_leave(),
                        paths,
                        screen,
                        &mut actions,
                    );
                }
            } else {
                if !dragdrop.active() {
                    dragdrop.set_active(true);
                    dragdrop.push_actions(
                        &section.name,
                        dragdrop.on_enter(),
                        paths,
                        screen,
                        &mut actions,
                    );
                }
                dragdrop.push_actions(
                    &section.name,
                    dragdrop.on_over(),
                    paths,
                    screen,
                    &mut actions,
                );
            }
        }
        Ok(actions)
    }

    pub fn dragdrop_leave(&mut self, paths: &[PathBuf]) -> Vec<DragDropAction> {
        let mut actions = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("disabled") {
                continue;
            }
            let Source::DragDrop(dragdrop) = &mut measure.source else {
                continue;
            };
            if dragdrop.active() {
                dragdrop.set_active(false);
                dragdrop.push_actions(
                    &section.name,
                    dragdrop.on_leave(),
                    paths,
                    [i32::MIN, i32::MIN],
                    &mut actions,
                );
            }
        }
        actions
    }

    pub fn dragdrop_drop(
        &mut self,
        paths: &[PathBuf],
        local: [f32; 2],
        screen: [i32; 2],
        skin: [f32; 2],
        layers: &[(String, [f32; 4])],
    ) -> Result<Vec<MeasureUpdate>> {
        if self.dragdrop_effect(local, skin, layers)? == DROPEFFECT_NONE.0 {
            return Ok(Vec::new());
        }
        let mut updates = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("disabled") {
                continue;
            }
            let Source::DragDrop(dragdrop) = &mut measure.source else {
                continue;
            };
            if !dragdrop.contains(local, &self.values, skin, layers)? {
                continue;
            }
            dragdrop.set_active(false);
            if paths.is_empty() {
                continue;
            }
            if dragdrop.modifies_files() && !self.permissions.allow_write {
                eprintln!("DragDrop blocked. Enable --allow-write for trusted skins.");
                continue;
            }
            let count = dragdrop.selected_count(paths.len());
            let mut actions = Vec::new();
            let mut processed = false;
            for (index, path) in paths.iter().take(count).enumerate() {
                let info = FileInfo::from_path(path);
                let destination = dragdrop.destination(&info);
                match dragdrop.perform_drop(path, destination.as_deref()) {
                    Ok(()) => {
                        processed = true;
                        dragdrop.set_value(info.file.clone());
                        if !dragdrop.on_drop().is_empty() {
                            actions.push(dragdrop.expand(
                                dragdrop.on_drop(),
                                &info,
                                index + 1,
                                screen,
                            ));
                        }
                    }
                    Err(error) => eprintln!("DragDrop [{}]: {error:#}", section.name),
                }
            }
            if processed {
                let value = dragdrop.value().to_owned();
                let reading = measure.reading(0., 1., Some(value))?;
                self.values.insert(section.name.clone(), reading);
                updates.push(MeasureUpdate {
                    name: section.name.clone(),
                    actions,
                });
            }
        }
        Ok(updates)
    }
}

fn merge_drop_effect(current: u32, next: u32) -> u32 {
    if next == DROPEFFECT_MOVE.0 || current == DROPEFFECT_MOVE.0 {
        DROPEFFECT_MOVE.0
    } else if next == DROPEFFECT_COPY.0 || current == DROPEFFECT_COPY.0 {
        DROPEFFECT_COPY.0
    } else if next == DROPEFFECT_LINK.0 || current == DROPEFFECT_LINK.0 {
        DROPEFFECT_LINK.0
    } else {
        DROPEFFECT_NONE.0
    }
}
