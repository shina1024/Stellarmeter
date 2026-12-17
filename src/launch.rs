use anyhow::{Context, Result, ensure};
use gpui::App;
use std::{path::Path, process::Command};

pub fn open(args: &[String], skin: &Path, cx: &App) -> Result<()> {
    let (target, params) = args.split_first().context("empty external action")?;
    let dir = skin.parent().context("missing skin folder")?;
    ensure!(!target.is_empty(), "empty target");
    if target.starts_with("http://") || target.starts_with("https://") {
        ensure!(params.is_empty(), "unexpected URL parameters");
        cx.open_url(url::Url::parse(target)?.as_str());
    } else if target.to_ascii_lowercase().ends_with(".exe") {
        Command::new(target).args(params).current_dir(dir).spawn()?;
    } else {
        ensure!(params.is_empty(), "arguments require an executable");
        let path = if target.ends_with(':') {
            dir.join(format!("{target}\\"))
        } else {
            dir.join(target)
        };
        cx.open_with_system(&path);
    }
    Ok(())
}
