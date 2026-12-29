//! Hilfe zum Verbinden: führt Schritt für Schritt durch die Einrichtung einer KI-App per MCP.

use crate::app::App;
use crate::assist::{exe, mcp_entry};
use crate::lang::t;
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint};
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Client {
    #[default]
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Antigravity,
    LmStudio,
    Other,
}
impl Client {
    pub const ALL: [Client; 6] = [Client::ClaudeCode, Client::ClaudeDesktop, Client::Codex, Client::Antigravity, Client::LmStudio, Client::Other];
    pub fn name(self) -> &'static str {
        match self {
            Client::ClaudeCode => "Claude Code",
            Client::ClaudeDesktop => "Claude Desktop",
            Client::Codex => "Codex",
            Client::Antigravity => "Antigravity",
            Client::LmStudio => "LM Studio",
            Client::Other => t("Andere App", "Another App"),
        }
    }
    /// Was zu kopieren ist: ein Befehl für das Terminal oder ein Eintrag für eine Datei.
    pub fn entry(self) -> String {
        let own = exe().display().to_string();
        let own = if own.contains(char::is_whitespace) { format!("\"{own}\"") } else { own };
        match self {
            Client::ClaudeCode => format!("claude mcp add --scope user pixelflop -- {own} mcp"),
            Client::Codex => format!("codex mcp add pixelflop -- {own} mcp"),
            _ => mcp_entry(),
        }
    }
    fn steps(self) -> Vec<&'static str> {
        let copy = t("Den Eintrag unten kopieren.", "Copy the entry below.");
        let paste = t("Eintrag einfügen und die Datei sichern. Steht dort schon „mcpServers“, kommt nur der Teil mit „pixelflop“ in dessen Klammern.", "Paste the entry and save the file. If “mcpServers” is already there, put only the “pixelflop” part inside its braces.");
        match self {
            Client::ClaudeCode => vec![
                t("Den Befehl unten kopieren, im Terminal einfügen und mit Eingabe ausführen.", "Copy the command below, paste it into the terminal and press Enter."),
                t("Zum Prüfen „claude mcp list“ eingeben. PixelFlop steht dann als verbunden in der Liste.", "To check, type “claude mcp list”. PixelFlop is then listed as connected."),
            ],
            Client::ClaudeDesktop => vec![copy, t("In der App „Settings“ öffnen, dort „Developer“ und „Edit Config“. Das zeigt die Datei claude_desktop_config.json.", "In the app, open “Settings”, then “Developer” and “Edit Config”. This shows the file claude_desktop_config.json."), paste, t("Die App ganz beenden und neu starten.", "Quit the app completely and start it again.")],
            Client::Codex => vec![
                t("Den Befehl unten kopieren, im Terminal einfügen und mit Eingabe ausführen.", "Copy the command below, paste it into the terminal and press Enter."),
                t("Er gilt für die Kommandozeile, die Erweiterung im Editor und die Desktop-App. Zum Prüfen „codex mcp list“ eingeben.", "It applies to the command line, the editor extension and the desktop app. To check, type “codex mcp list”."),
            ],
            Client::Antigravity => vec![
                copy,
                t("In der App zu „Plugins“, „Installed“ und „MCP Servers“ gehen. „Copy Config File Path“ nennt die Datei. Im Editor führen die drei Punkte im Agentenbereich über „MCP Servers“ und „Manage MCP Servers“ zu „View raw config“.", "In the app, go to “Plugins”, “Installed” and “MCP Servers”. “Copy Config File Path” gives you the file. In the editor, use the three dots in the agent panel, then “MCP Servers”, “Manage MCP Servers” and “View raw config”."),
                paste,
            ],
            Client::LmStudio => vec![copy, t("Rechts den Reiter „Program“ öffnen, dann „Install“ und „Edit mcp.json“.", "Open the “Program” tab on the right, then “Install” and “Edit mcp.json”."), paste],
            Client::Other => vec![copy, t("In der App nach den Einstellungen für MCP-Server suchen. Gebraucht wird ein lokaler Server, oft „stdio“ genannt.", "Look for the MCP server settings in the app. You need a local server, often called “stdio”."), paste],
        }
    }
}

impl App {
    /// Öffnet die Einstellungen an der Stelle mit der Anleitung.
    pub fn open_connect(&mut self) {
        self.open_prefs(crate::prefs::Page::Ai);
        self.help.guide = true;
    }
    pub fn connect_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let top = ui.label(RichText::new(t("So verbindest du deine KI-App", "How to Connect Your AI App")).font(semibold(12.5)));
        if std::mem::take(&mut self.help.guide) {
            top.scroll_to_me(Some(Align::TOP));
        }
        hint(ui, t("Damit arbeitet deine KI-App direkt mit PixelFlop, auch mit deinem Abo und ohne API-Schlüssel. Geschrieben wird in der KI-App.", "This lets your AI app work directly with PixelFlop, also with your subscription and without an API key. You chat in the AI app."));
        crate::dialogs::field(ui, t("KI-App", "AI app"), |ui| _ = choice(ui, "ai-client", &mut self.help.client, &Client::ALL.map(|c| (c, c.name())), 220.0));
        let c = self.help.client;
        let mut steps = vec![];
        if !self.set.ai.live {
            steps.push(t("Oben „MCP-Clients dürfen im offenen Fenster mitarbeiten“ einschalten, damit du im Fenster siehst, was die KI tut.", "Turn on “MCP clients may work in the open window” above, so you can see in the window what the AI does."));
        }
        steps.extend(c.steps());
        steps.push(t("In der KI-App ausprobieren, etwa mit: „Lege in PixelFlop ein neues Bild an und male einen roten Kreis.“", "Try it in the AI app, for example: “Create a new image in PixelFlop and paint a red circle.”"));
        for (i, s) in steps.iter().enumerate() {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 9.0, k.soft);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, (i + 1).to_string(), semibold(11.0), k.accent2);
                ui.add(Label::new(RichText::new(*s).size(12.5)).wrap());
            });
        }
        let entry = c.entry();
        Frame::new().fill(k.panel2).stroke(Stroke::new(1.0, k.border)).corner_radius(k.rad(0.7)).inner_margin(9.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(&entry).monospace().size(11.5)).selectable(true).wrap());
        });
        ui.horizontal(|ui| {
            if ui.button(t("Kopieren", "Copy")).clicked() {
                ui.ctx().copy_text(entry);
                self.toast(t("Kopiert.", "Copied."));
            }
            hint(ui, t("PixelFlop danach an derselben Stelle lassen, sonst findet die KI-App es nicht mehr.", "Keep PixelFlop in the same place afterwards, otherwise the AI app cannot find it."));
        });
        ui.add_space(6.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_start_our_server() {
        for c in Client::ALL {
            let e = c.entry();
            assert!(e.contains("pixelflop") && e.contains("mcp") && !c.steps().is_empty(), "{e}");
            assert_eq!(e.starts_with('{'), !matches!(c, Client::ClaudeCode | Client::Codex));
        }
    }
}
