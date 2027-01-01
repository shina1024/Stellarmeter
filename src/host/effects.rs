use crate::{
    Widget,
    runtime::{Effect, Effects},
};
use gpui::{AppContext, Context, Window};
use stellarmeter_policy::Permissions;

impl Effect {
    fn missing_permission(&self, permissions: Permissions) -> Option<&'static str> {
        match self {
            Self::Media(_) => (!permissions.allow_media).then_some("--allow-media"),
            Self::Write(_) | Self::Wallpaper(_) => {
                (!permissions.allow_write).then_some("--allow-write")
            }
            Self::Open(_)
            | Self::Sound(_)
            | Self::Properties(_)
            | Self::ContextMenu(_)
            | Self::Key(_)
            | Self::WindowMessage(_)
            | Self::UDisk(_)
            | Self::Recycle(_) => (!permissions.allow_launch).then_some("--allow-launch"),
            Self::Clipboard(_)
            | Self::Host(_)
            | Self::Window(_)
            | Self::Timer(_)
            | Self::MouseCapture(_)
            | Self::SkinMenu(_)
            | Self::Visibility(_) => None,
        }
    }
}

impl Widget {
    pub(super) fn dispatch_effects(
        &mut self,
        effects: &mut Effects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut queue = std::collections::VecDeque::from(std::mem::take(&mut effects.commands));
        let mut publications = 0;
        while let Some(effect) = queue.pop_front() {
            if let Some(flag) = effect.missing_permission(self.skin.measures.permissions) {
                eprintln!("Action blocked. Enable {flag} for trusted skins.");
                continue;
            }
            if matches!(effect, Effect::Media(_)) && publications >= 1024 {
                eprintln!("Media command limit reached");
                break;
            }
            let result = (|| -> anyhow::Result<()> {
                match effect {
                    Effect::Write(change) => {
                        let mut changes = vec![change];
                        while let Some(Effect::Write(next)) =
                            queue.pop_front_if(|e| matches!(e, Effect::Write(_)))
                        {
                            changes.push(next);
                        }
                        crate::persist::save(&self.skin.ini, changes);
                    }
                    Effect::Host(action) => {
                        let mut actions = vec![action];
                        while let Some(Effect::Host(next)) =
                            queue.pop_front_if(|e| matches!(e, Effect::Host(_)))
                        {
                            actions.push(next);
                        }
                        self.post(actions, window, cx);
                    }
                    Effect::Media(command) => {
                        let result =
                            self.skin
                                .measures
                                .execute_media(command)
                                .and_then(|updates| {
                                    if updates.is_empty() || self.closing || effects.close {
                                        return Ok(None);
                                    }
                                    publications += 1;
                                    crate::fetch::finish_updates(self, window, updates)
                                });
                        match result {
                            Ok(Some(next)) => {
                                effects.redraw |= next.redraw;
                                effects.refresh |= next.refresh;
                                effects.restart_timer |= next.restart_timer;
                                if next.editor.is_some() {
                                    effects.editor = next.editor;
                                }
                                if next.close {
                                    effects.close = true;
                                    queue.clear();
                                }
                                for command in next.commands.into_iter().rev() {
                                    queue.push_front(command);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => eprintln!("Media: {error:#}"),
                        }
                    }
                    Effect::Clipboard(text) => {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text))
                    }
                    Effect::Wallpaper(request) => crate::desktop::wallpaper::apply(&request)?,
                    Effect::Open(args) => crate::launch::open(&args, &self.path, cx)?,
                    Effect::Sound(command) => crate::desktop::sound::execute(command)?,
                    Effect::Properties(path) => {
                        let path = crate::launch::resolve(&path, &self.path)?;
                        cx.background_spawn(async move {
                            if let Err(error) = crate::launch::properties(&path) {
                                eprintln!("Properties: {error:#}");
                            }
                        })
                        .detach();
                    }
                    Effect::ContextMenu(path) => {
                        let path = crate::launch::resolve(&path, &self.path)?;
                        let hwnd = crate::desktop::handle(window)?;
                        let area = crate::desktop::bounds(window)?;
                        cx.spawn(async move |_, _| {
                            if let Err(error) = crate::launch::context_menu(&path, hwnd, area) {
                                eprintln!("ContextMenu: {error:#}");
                            }
                        })
                        .detach();
                    }
                    Effect::Key(key) => crate::desktop::keys::send(key)?,
                    Effect::WindowMessage(request) => request.send()?,
                    Effect::UDisk(command) if command.background => {
                        cx.background_spawn(async move {
                            if let Err(error) = command.execute() {
                                eprintln!("UDisk: {error:#}");
                            }
                        })
                        .detach();
                    }
                    Effect::UDisk(command) => command.execute()?,
                    Effect::Recycle(command) => crate::recycle::execute(command, &self.path, cx)?,
                    _ if self.closing => {}
                    Effect::Window(action) => self.apply_window(action, window, cx)?,
                    Effect::Timer(request) => self.schedule(request, window, cx),
                    Effect::MouseCapture(command) => {
                        self.apply_mouse_capture(vec![command], window, cx)
                    }
                    Effect::SkinMenu(kind) => {
                        crate::desktop::menu::show_skin_menu(self, kind, window, cx)
                    }
                    Effect::Visibility(change) => self.apply_visibility_change(change, window, cx),
                }
                Ok(())
            })();
            if let Err(error) = result {
                eprintln!("Skin action: {error:#}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{AudioAction, MediaCommand};
    use stellarmeter_policy::ExecutionMode;

    #[test]
    fn only_live_media_permission_enables_audio_control() {
        let mute = Effect::Media(MediaCommand::Audio("speaker".into(), AudioAction::Mute));
        let mut permissions = Permissions {
            allow_launch: true,
            ..Default::default()
        };
        assert_eq!(mute.missing_permission(permissions), Some("--allow-media"));
        permissions.allow_media = true;
        assert_eq!(
            mute.missing_permission(permissions.for_mode(ExecutionMode::Live)),
            None
        );
        for mode in [ExecutionMode::Preview, ExecutionMode::Check] {
            assert_eq!(
                mute.missing_permission(permissions.for_mode(mode)),
                Some("--allow-media")
            );
        }
    }
}
