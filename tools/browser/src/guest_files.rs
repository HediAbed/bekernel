use crate::error::Outcome;
use crate::screen::Color;
use crate::tab::Tab;
use crate::terminal::run_command;

pub const EDITOR_FILE: &str = "/tmp/priority-measure.txt";
pub const PAGE_FILE: &str = "/tmp/priority-measure.html";
pub const PAGE_COLOR: Color = [255, 0, 255];
pub const START_PAGE_FILE: &str = "/tmp/priority-start.html";
pub const START_TEXT_FILE: &str = "/tmp/priority-start.txt";
const EDITOR_SETTINGS_FILE: &str = "~/.config/VSCodium/User/settings.json";
const EDITOR_SETTINGS: &str = r#"{"security.workspace.trust.enabled":false,"editor.cursorBlinking":"solid"}"#;
const EDITOR_LINES: u32 = 4000;
const LINE_PREFIX: &str = "line_";
const PAGE_BACKGROUND: &str = "#f0f";
const START_PAGE_BACKGROUND: &str = "#00f";
const START_TEXT: &str = "start";
const SETUP_COMMAND_COUNT: usize = 5;

fn setup_commands() -> [String; SETUP_COMMAND_COUNT] {
    [
        format!("echo '{EDITOR_SETTINGS}'>{EDITOR_SETTINGS_FILE}"),
        format!("seq 1 {EDITOR_LINES}|sed s/^/{LINE_PREFIX}/>{EDITOR_FILE}"),
        format!("echo '<body style=background:{PAGE_BACKGROUND}>'>{PAGE_FILE}"),
        format!("echo '<body style=background:{START_PAGE_BACKGROUND}>'>{START_PAGE_FILE}"),
        format!("echo {START_TEXT}>{START_TEXT_FILE}"),
    ]
}

pub fn prepare_guest_files(tab: &Tab) -> Outcome<()> {
    run_command(tab, &setup_commands().join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_writes_the_editor_file_the_two_pages_and_the_start_text() {
        let commands = setup_commands();
        assert_eq!(
            commands[0],
            r#"echo '{"security.workspace.trust.enabled":false,"editor.cursorBlinking":"solid"}'>~/.config/VSCodium/User/settings.json"#
        );
        assert!(commands[1].contains("seq 1 4000|sed s/^/line_/>/tmp/priority-measure.txt"));
        assert!(commands[2].contains("background:#f0f>'>/tmp/priority-measure.html"));
        assert!(commands[3].contains("background:#00f>'>/tmp/priority-start.html"));
        assert_eq!(commands[4], "echo start>/tmp/priority-start.txt");
    }
}
