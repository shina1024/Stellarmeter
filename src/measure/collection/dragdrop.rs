use super::{MeasureUpdate, Measures, Source};
use crate::measure::{DragDropAction, dragdrop::FileInfo};
use anyhow::Result;
use std::path::PathBuf;

impl Measures {
    fn dragdrop_covered(
        &self,
        local: [f32; 2],
        skin: [f32; 2],
        layers: &[(String, [f32; 4])],
    ) -> Result<bool> {
        for (section, measure) in &self.entries {
            if section.enabled("disabled") {
                continue;
            }
            if let Source::DragDrop(dragdrop) = &measure.source
                && dragdrop.contains(local, &self.values, skin, layers)?
            {
                return Ok(true);
            }
        }
        Ok(false)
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
        let covered = self.dragdrop_covered(local, skin, layers)?;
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
        if !self.dragdrop_covered(local, skin, layers)? {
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
            if dragdrop.modifies_files() && !self.allow_writes {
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
