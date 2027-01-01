use super::{Clock, Measure, MeasureResolver, Measures, ScriptAccess, Source};
use crate::{
    ini::Ini,
    measure::{Frame, script},
    metrics::Sample,
    section::Target,
};
use anyhow::{Context, Result};

pub struct Pass {
    index: usize,
    sample: Sample,
    clock: Clock,
    target: Option<Target>,
}
pub struct Interrupted {
    pub pass: Pass,
    pub name: String,
    pub actions: Vec<String>,
    pub commands: Vec<script::Command>,
}

impl Measures {
    #[cfg(test)]
    pub fn update(
        &mut self,
        ini: &Ini,
        clock: Clock,
        target: Option<Target>,
    ) -> Result<Option<Interrupted>> {
        self.update_measured(ini, clock, target, None)
    }

    pub fn update_measured(
        &mut self,
        ini: &Ini,
        clock: Clock,
        target: Option<Target>,
        text_measure: Option<&crate::meter::TextMeasure<'_>>,
    ) -> Result<Option<Interrupted>> {
        if target.is_none() {
            self.counter += 1;
        }
        self.resume_measured(
            ini,
            Pass {
                index: 0,
                sample: Sample::default(),
                clock,
                target,
            },
            text_measure,
        )
    }

    pub fn resume_measured(
        &mut self,
        ini: &Ini,
        mut pass: Pass,
        text_measure: Option<&crate::meter::TextMeasure<'_>>,
    ) -> Result<Option<Interrupted>> {
        let mut parents = self.resolve_nowplaying_parents();
        let access = ScriptAccess::new(self.permissions, text_measure);
        let mut frame = Frame {
            services: &self.services,
            displays: &ini.displays,
            ini,
            now: pass.clock.now,
            locale: pass.clock.locale,
            counter: self.counter,
            sample: pass.sample,
            permissions: self.permissions,
        };
        while pass.index < self.entries.len() {
            let index = pass.index;
            pass.index += 1;
            let section_name = self.entries[index].0.name.clone();
            let (before, rest) = self.entries.split_at_mut(index);
            let (entry, after) = rest.split_first_mut().unwrap();
            let (section, measure) = entry;
            let forced = match pass.target.as_ref() {
                Some(target) => {
                    if !section.matches(target) {
                        continue;
                    }
                    section.force_ready();
                    true
                }
                None => false,
            };
            if !forced && !section.ready() {
                if !section.enabled("paused") && !section.enabled("disabled") {
                    section.due(None);
                }
                continue;
            }
            let mut commands = Vec::new();
            let (updated, dynamic) = {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    access,
                    &*before,
                    Some((section_name.as_str(), &*measure)),
                    &*after,
                );
                let dynamic = if matches!(
                    &measure.source,
                    Source::Chameleon(chameleon) if chameleon.is_parent()
                ) && !section.dirty
                    && !section.enabled("dynamicvariables")
                {
                    Some(crate::section::resolve_with_custom(
                        ini,
                        &section_name,
                        &self.values,
                        Some(&resolver),
                    )?)
                } else {
                    None
                };
                let updated = section.update(ini, &self.values, Some(&resolver), |options| {
                    Measure::parse_for(options, &section_name, self.permissions.allow_plugins)
                })?;
                commands.extend(resolver.take_commands());
                (updated, dynamic)
            };
            if let Some(mut new) = updated {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    access,
                    &*before,
                    None,
                    &*after,
                );
                new.inherit(measure, &resolver);
                commands.extend(resolver.take_commands());
                let key = section_name.to_ascii_lowercase();
                if let Source::NowPlaying(next) = &mut new.source {
                    if let Some(kind) = next.direct_kind() {
                        parents.insert(key.clone(), kind);
                    } else {
                        parents.remove(&key);
                    }
                    next.service = self.services.media.clone();
                    next.resolve_parent(&parents);
                } else {
                    parents.remove(&key);
                }
                *measure = new;
                let handle = {
                    let resolver = MeasureResolver::split(
                        &self.plugins,
                        ini,
                        &self.values,
                        access,
                        &*before,
                        None,
                        &*after,
                    );
                    measure.initialize_plugin(&section_name, ini, &self.values, Some(&resolver))
                };
                if let Some(handle) = handle {
                    self.plugins.insert(key, handle);
                } else {
                    self.plugins.remove(&key);
                }
            }
            if let Some(options) = dynamic {
                measure.update_dynamic_options(&options);
            }
            let paused = section.enabled("paused");
            let disabled = section.enabled("disabled");
            if disabled && let Source::AudioLevel(level) = &mut measure.source {
                level.disable();
            }
            if self.permissions.allow_script
                && let Source::Script(script) = &measure.source
            {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    access,
                    &*before,
                    Some((section_name.as_str(), &*measure)),
                    &*after,
                );
                let view = script::View {
                    ini,
                    section: &section.name,
                    caller: &section.name,
                    values: &self.values,
                    custom: Some(&resolver),
                    allow_writes: self.permissions.allow_write,
                    clock: Some(pass.clock),
                    counter: self.counter,
                    measure: text_measure,
                    scripts: Some(&resolver),
                    depth: 0,
                };
                script.initialize(view, &section.options, &mut commands)?;
                if !paused && !disabled {
                    script.update(view, &mut commands)?;
                }
                commands.extend(resolver.take_commands());
            }
            if paused || disabled {
                if disabled
                    && !paused
                    && let Some(reading) = self.values.get_mut(&section.name)
                {
                    reading.value = 0.;
                    reading.fraction = if reading.max > reading.min {
                        ((reading.value - reading.min) / (reading.max - reading.min)).clamp(0., 1.)
                    } else {
                        0.
                    };
                }
                if disabled && !paused {
                    measure.events.reset_state();
                }
                if !commands.is_empty() {
                    pass.sample = frame.sample;
                    return Ok(Some(Interrupted {
                        pass,
                        name: section.name.clone(),
                        actions: Vec::new(),
                        commands,
                    }));
                }
                continue;
            }
            if forced {
                section.due(pass.target.as_ref());
            } else {
                section.due(None);
            }
            if let Source::File(file) = &mut measure.source {
                if self.permissions.allow_write {
                    file.enable_icon_export(ini, &section.options)
                        .with_context(|| format!("[{}] IconPath", section.name))?;
                }
                file.update(ini, self.background_updates)
                    .with_context(|| format!("[{}]", section.name))?;
                if file.pending()
                    || file.parent().is_some_and(|name| {
                        self.values.get(name).is_some_and(|r| r.files.is_none())
                    })
                {
                    if file.textual()
                        && let Some(value) = self.values.get_mut(&section.name)
                    {
                        value.text.get_or_insert_default();
                    }
                    continue;
                }
            }
            if self.background_updates
                && let Source::NowPlaying(player) = &mut measure.source
            {
                player.due = true;
                continue;
            }
            let pending_change = match &mut measure.source {
                Source::CursorColor(color) => {
                    color.sample(ini, self.permissions.allow_write, false);
                    false
                }
                Source::DragDrop(dragdrop) => dragdrop.take_pending_change(),
                _ => false,
            };
            let next = {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    access,
                    &*before,
                    None,
                    &*after,
                );
                let next = measure
                    .read(&mut frame, &self.values, Some(&resolver))
                    .with_context(|| format!("[{}]", section.name))?;
                commands.extend(resolver.take_commands());
                next
            };
            if let Source::Plugin(plugin) = &measure.source {
                commands.extend(plugin.take_commands().into_iter().map(script::Command::Raw));
            }
            let actions = measure.publish(section, &mut self.values, next, pending_change, ini)?;
            if !actions.is_empty() || !commands.is_empty() {
                pass.sample = frame.sample;
                return Ok(Some(Interrupted {
                    pass,
                    name: section.name.clone(),
                    actions,
                    commands,
                }));
            }
        }
        Ok(None)
    }
}
