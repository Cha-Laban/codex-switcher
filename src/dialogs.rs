use crate::models::*;

use rfd::{MessageButtons, MessageDialog, MessageDialogResult};

pub fn choice(msg: &str, yes: &str, no: &str) -> Result<bool> {
    let result = MessageDialog::new()
        .set_title("Codex Switcher")
        .set_description(format!("{msg}\n\n是  ·  {yes}      否  ·  {no}"))
        .set_buttons(MessageButtons::YesNoCancelCustom(
            yes.into(),
            no.into(),
            "取消".into(),
        ))
        .show();
    match result {
        MessageDialogResult::Yes => Ok(true),
        MessageDialogResult::No => Ok(false),
        MessageDialogResult::Custom(s) if s == yes => Ok(true),
        MessageDialogResult::Custom(s) if s == no => Ok(false),
        _ => Err("已取消".into()),
    }
}
pub fn confirm(msg: &str) -> Result<()> {
    if MessageDialog::new()
        .set_title("Codex Switcher")
        .set_description(msg)
        .set_buttons(MessageButtons::OkCancel)
        .show()
        == MessageDialogResult::Ok
    {
        Ok(())
    } else {
        Err("已取消".into())
    }
}
