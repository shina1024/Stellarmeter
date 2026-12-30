use super::Bang;
use crate::formula::number;
use anyhow::Result;

#[derive(Clone)]
pub enum TextEdit {
    Focus,
    Submit,
    Dismiss,
    Clear,
    Reset,
    SetText(String),
    Scroll(Option<i32>),
    Select(usize, usize),
}

pub(super) fn parse(verb: &str, args: &[&str], current: &str) -> Result<Bang> {
    let arity = match verb {
        "focus" | "submit" | "clear" | "reset" | "resetscroll" | "selectall" => 0,
        "settext" | "scrollbyline" => 1,
        "select" => 2,
        "dismiss" if args.is_empty() => {
            return Ok(Bang::TextEdit(String::new(), TextEdit::Dismiss));
        }
        _ => return Err(super::incorrect_arguments(&format!("textedit:{verb}"))),
    };
    let explicit = args.len() == arity + 1;
    let (name, args) = if args.len() == arity {
        (current, args)
    } else if explicit {
        (args[0], &args[1..])
    } else {
        return Err(super::incorrect_arguments(&format!("textedit:{verb}")));
    };
    let command = match (verb, args) {
        ("focus", []) => TextEdit::Focus,
        ("submit", []) => TextEdit::Submit,
        ("clear", []) => TextEdit::Clear,
        ("reset", []) => TextEdit::Reset,
        ("settext", [text]) => TextEdit::SetText((*text).into()),
        ("resetscroll", []) => TextEdit::Scroll(None),
        ("scrollbyline", [n]) => TextEdit::Scroll(Some(number(n)? as i32)),
        ("selectall", []) => TextEdit::Select(0, usize::MAX),
        ("select", [start, length]) => TextEdit::Select(number(start)?.max(0.) as usize, {
            let n = number(length)?;
            if n < 0. { usize::MAX } else { n as usize }
        }),
        _ => return Err(super::incorrect_arguments(&format!("textedit:{verb}"))),
    };
    if explicit && let Some(group) = super::group_selector(name) {
        Ok(Bang::TextEditGroup(group.into(), command))
    } else {
        Ok(Bang::TextEdit(name.to_ascii_lowercase(), command))
    }
}
