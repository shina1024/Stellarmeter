mod commands;
pub use commands::*;

pub enum Effect {
    Host(crate::bang::HostAction),
    Window(crate::bang::WindowAction),
    Write(crate::persist::Change),
    Open(Vec<String>),
    Properties(String),
    ContextMenu(String),
    Key(Key),
    WindowMessage(SendRequest),
    UDisk(DiskCommand),
    Recycle(RecycleCommand),
    Sound(Sound),
    Timer(crate::timer::Request),
    MouseCapture(crate::measure::MouseCaptureCommand),
    Clipboard(String),
    Wallpaper(Wallpaper),
    SkinMenu(MenuKind),
    Visibility(crate::skin::VisibilityChange),
    Media(crate::measure::MediaCommand),
}
