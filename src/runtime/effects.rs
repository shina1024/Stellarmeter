use crate::effect::Effect;

#[derive(Default)]
pub struct Effects {
    pub commands: Vec<Effect>,
    pub redraw: bool,
    pub refresh: bool,
    pub close: bool,
    pub restart_timer: bool,
    pub editor: Option<Box<crate::editor::Prompt>>,
}
