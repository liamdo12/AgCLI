//! One entry per setting: where it lives in the file, its label and description, and the
//! control that edits it. The Settings screen, its search and the import change list
//! all read this table, so a setting is described in exactly one place.

/// A page of the Settings screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    General,
    Appearance,
    TabsGroups,
    Keyboard,
    Notifications,
    ClaudeCode,
    Advanced,
}

impl Section {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Appearance,
        Self::TabsGroups,
        Self::Keyboard,
        Self::Notifications,
        Self::ClaudeCode,
        Self::Advanced,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::TabsGroups => "Tabs & groups",
            Self::Keyboard => "Keyboard",
            Self::Notifications => "Notifications",
            Self::ClaudeCode => "Claude Code",
            Self::Advanced => "Advanced",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::General => "Shell, new tabs and what happens at launch.",
            Self::Appearance => "Theme, font and cursor.",
            Self::TabsGroups => "The tab bar, hover previews, layouts and group presets.",
            Self::Keyboard => "Option key, secure input and shortcuts.",
            Self::Notifications => "When AgCLI gets your attention.",
            Self::ClaudeCode => "The Claude panel and Claude Code's own settings.",
            Self::Advanced => "Scrollback, memory, diagnostics and backups.",
        }
    }
}

/// How a setting is edited.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Switch,
    /// A fixed set of values: (value as written in the file, label).
    Choice(&'static [(&'static str, &'static str)]),
    Stepper {
        min: f32,
        max: f32,
        step: f32,
    },
    Slider {
        min: f32,
        max: f32,
        step: f32,
    },
    Text,
    /// A dedicated editor (shell menu, font menu, preset list, section order).
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingDescriptor {
    /// `section.key` as in `settings.json`.
    pub path: &'static str,
    pub section: Section,
    pub label: &'static str,
    pub description: &'static str,
    /// Extra words the search matches.
    pub keywords: &'static str,
    pub control: Control,
}

impl SettingDescriptor {
    pub fn find(path: &str) -> Option<&'static SettingDescriptor> {
        DESCRIPTORS.iter().find(|d| d.path == path)
    }

    /// Whether the search text matches the label, description or keywords
    /// (case-insensitive; accents are folded by the caller).
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || [self.label, self.description, self.keywords, self.section.title()]
                .iter()
                .any(|text| text.to_lowercase().contains(&q))
    }
}

const fn d(
    path: &'static str,
    section: Section,
    label: &'static str,
    description: &'static str,
    keywords: &'static str,
    control: Control,
) -> SettingDescriptor {
    SettingDescriptor {
        path,
        section,
        label,
        description,
        keywords,
        control,
    }
}

use Control::*;
use Section::*;

pub static DESCRIPTORS: &[SettingDescriptor] = &[
    // General
    d(
        "general.shell",
        General,
        "Default shell",
        "The program new tabs start. Empty uses $SHELL.",
        "zsh bash fish program",
        Custom,
    ),
    d(
        "general.loginShell",
        General,
        "Run as login shell",
        "Start the shell with -l so PATH matches Terminal.app.",
        "path profile",
        Switch,
    ),
    d(
        "general.newTabFolder",
        General,
        "New tabs open in",
        "The folder a new tab starts in.",
        "cwd directory working",
        Choice(&[
            ("home", "Home"),
            ("groupFolder", "Group folder"),
            ("currentFolder", "Current folder"),
        ]),
    ),
    d(
        "general.onLaunch",
        General,
        "On launch",
        "What AgCLI opens when it starts.",
        "startup restore session",
        Choice(&[
            ("restore", "Restore last session"),
            ("newTab", "Open one new tab"),
        ]),
    ),
    d(
        "general.confirmCloseRunning",
        General,
        "Ask before closing running tabs",
        "Confirm before closing a tab that is running a program.",
        "close quit prompt",
        Switch,
    ),
    d(
        "general.checkForUpdates",
        General,
        "Check for updates automatically",
        "Look for a newer release on GitHub once a day. Nothing is downloaded without you.",
        "update release version",
        Switch,
    ),
    // Appearance
    d(
        "appearance.theme",
        Appearance,
        "Theme",
        "Dark, light, or follow macOS.",
        "dark light color colour mode",
        Custom,
    ),
    d(
        "appearance.fontFamily",
        Appearance,
        "Font",
        "Monospaced font for terminals.",
        "typeface family",
        Custom,
    ),
    d(
        "appearance.fontSize",
        Appearance,
        "Font size",
        "Terminal text size in points.",
        "zoom text size",
        Stepper {
            min: 9.0,
            max: 24.0,
            step: 1.0,
        },
    ),
    d(
        "appearance.lineSpacing",
        Appearance,
        "Line spacing",
        "Space between lines, as a multiple of the font size.",
        "line height leading",
        Slider {
            min: 1.0,
            max: 2.0,
            step: 0.05,
        },
    ),
    d(
        "appearance.ligatures",
        Appearance,
        "Ligatures",
        "Join character pairs like -> and != into one glyph.",
        "font",
        Switch,
    ),
    d(
        "appearance.cursorShape",
        Appearance,
        "Cursor shape",
        "How the text cursor looks.",
        "caret",
        Choice(&[("block", "Block"), ("bar", "Bar"), ("underline", "Underline")]),
    ),
    d(
        "appearance.cursorBlink",
        Appearance,
        "Blinking cursor",
        "Blink the cursor. Off while Reduce Motion is on.",
        "caret animation",
        Switch,
    ),
    // Tabs & groups
    d(
        "tabs.position",
        TabsGroups,
        "Tab position",
        "Tabs in a sidebar or in a strip above the terminals.",
        "vertical horizontal sidebar strip bar",
        Choice(&[("vertical", "Vertical"), ("horizontal", "Horizontal")]),
    ),
    d(
        "tabs.hoverPreview",
        TabsGroups,
        "Preview when hovering a tab",
        "Show a card with the tab's status and output.",
        "hover card tooltip",
        Switch,
    ),
    d(
        "tabs.previewShowsOutput",
        TabsGroups,
        "Show latest output in the preview",
        "Turn off while screen sharing.",
        "privacy hover card",
        Switch,
    ),
    d(
        "tabs.previewDelay",
        TabsGroups,
        "Preview delay",
        "How long to hover before the card appears.",
        "hover",
        Choice(&[
            ("instant", "Instant"),
            ("halfSecond", "0.5 s"),
            ("oneSecond", "1 s"),
        ]),
    ),
    d(
        "tabs.maxOnScreen",
        TabsGroups,
        "Most tabs on screen",
        "How many tabs can be tiled at once.",
        "layout split panels tile",
        Choice(&[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")]),
    ),
    d(
        "tabs.newTabPlacement",
        TabsGroups,
        "Where ⌘T puts new tabs",
        "Position of a new tab in the list.",
        "new tab order",
        Choice(&[
            ("endOfGroup", "End of the group"),
            ("afterFocused", "After the focused tab"),
        ]),
    ),
    d(
        "tabs.statusIcons",
        TabsGroups,
        "Status icons on tabs",
        "Running, done, error and bell marks.",
        "badge indicator",
        Switch,
    ),
    d(
        "tabs.sidebarWidth",
        TabsGroups,
        "Sidebar width",
        "Width of the vertical tab sidebar.",
        "size",
        Slider {
            min: 220.0,
            max: 400.0,
            step: 10.0,
        },
    ),
    d(
        "tabs.startCollapsed",
        TabsGroups,
        "Start with the sidebar collapsed",
        "Show the narrow rail when a window opens.",
        "rail hide",
        Switch,
    ),
    d(
        "tabs.groupPresets",
        TabsGroups,
        "Group presets",
        "Named groups with a colour and folder, offered by New group.",
        "template",
        Custom,
    ),
    // Keyboard
    d(
        "keyboard.optionAsMeta",
        Keyboard,
        "Option as Meta",
        "Which Option key sends Esc+key instead of special characters.",
        "alt meta emacs",
        Choice(&[
            ("none", "None"),
            ("left", "Left"),
            ("right", "Right"),
            ("both", "Both"),
        ]),
    ),
    d(
        "keyboard.secureKeyboardEntry",
        Keyboard,
        "Secure Keyboard Entry",
        "Stop other apps from reading your keystrokes.",
        "security password",
        Switch,
    ),
    // Notifications
    d(
        "notifications.bellHidden",
        Notifications,
        "Notify when a hidden tab rings",
        "A macOS notification when a tab that is not on screen rings the bell.",
        "bell alert",
        Switch,
    ),
    d(
        "notifications.bounceDock",
        Notifications,
        "Bounce the Dock icon",
        "When a hidden tab needs you and AgCLI is in the background.",
        "dock attention",
        Switch,
    ),
    d(
        "notifications.longCommand",
        Notifications,
        "Notify when a long command finishes",
        "In a tab that is not on screen.",
        "done finished",
        Switch,
    ),
    d(
        "notifications.longCommandSeconds",
        Notifications,
        "Long command means at least",
        "Seconds a command must run before it counts as long.",
        "duration",
        Stepper {
            min: 5.0,
            max: 300.0,
            step: 5.0,
        },
    ),
    d(
        "notifications.collapsedGroupAttention",
        Notifications,
        "Attention icons on collapsed groups",
        "Show bell and error marks on a collapsed group.",
        "badge",
        Switch,
    ),
    // Claude Code
    d(
        "claude.panelPosition",
        ClaudeCode,
        "Panel position",
        "Where the Claude panel opens beside a claude tab.",
        "harness panel",
        Choice(&[("right", "Right side"), ("bottom", "Bottom"), ("off", "Off")]),
    ),
    d(
        "claude.panelAutoOpen",
        ClaudeCode,
        "Open automatically",
        "Open the panel when claude starts in a tab.",
        "panel",
        Switch,
    ),
    d(
        "claude.sections",
        ClaudeCode,
        "Panel sections",
        "Which sections show, and their order.",
        "context timeline usage tools skills mcp subagents",
        Custom,
    ),
    d(
        "claude.thinking",
        ClaudeCode,
        "Thinking display",
        "How much of Claude's thinking the timeline shows.",
        "reasoning",
        Choice(&[("off", "Off"), ("summary", "Summary"), ("full", "Full text")]),
    ),
    d(
        "claude.showToolIo",
        ClaudeCode,
        "Show tool inputs and results",
        "Let timeline steps expand to show input, output or diff.",
        "tools diff",
        Switch,
    ),
    d(
        "claude.contextWarnPercent",
        ClaudeCode,
        "Context warning at",
        "Percent of the context window that turns the badge amber.",
        "compact tokens",
        Stepper {
            min: 50.0,
            max: 95.0,
            step: 5.0,
        },
    ),
    d(
        "claude.usageWarnPercent",
        ClaudeCode,
        "Usage-limit warning at",
        "Percent of a usage limit that shows a warning.",
        "limits rate",
        Stepper {
            min: 50.0,
            max: 95.0,
            step: 5.0,
        },
    ),
    d(
        "claude.notifyWhenNeeded",
        ClaudeCode,
        "Notify when Claude needs you",
        "A notification when a claude tab that isn't on screen waits for you or finishes.",
        "permission waiting done finished",
        Switch,
    ),
    d(
        "claude.contextBadge",
        ClaudeCode,
        "ctx badge on claude tabs",
        "Show context use (ctx NN%) on claude tabs.",
        "tokens",
        Switch,
    ),
    d(
        "claude.statusBarItem",
        ClaudeCode,
        "Model, cost and context in the status bar",
        "For the focused claude tab.",
        "status bar",
        Switch,
    ),
    d(
        "claude.themeSync",
        ClaudeCode,
        "Keep Claude Code's theme in sync",
        "Rewrite Claude Code's theme when AgCLI's theme changes.",
        "colors",
        Switch,
    ),
    // Advanced
    d(
        "advanced.scrollback",
        Advanced,
        "Scrollback",
        "Lines of history each tab keeps.",
        "history lines buffer",
        Choice(&[
            ("1k", "1,000"),
            ("10k", "10,000"),
            ("50k", "50,000"),
            ("100k", "100,000"),
            ("unlimited", "Unlimited (on disk)"),
        ]),
    ),
    d(
        "advanced.memoryCapMb",
        Advanced,
        "Scrollback memory cap",
        "Memory per tab before older history moves to disk (MB).",
        "ram limit",
        Stepper {
            min: 64.0,
            max: 4096.0,
            step: 64.0,
        },
    ),
    d(
        "advanced.term",
        Advanced,
        "TERM value",
        "Terminal type reported to programs.",
        "terminfo xterm",
        Text,
    ),
    d(
        "advanced.shellIntegration",
        Advanced,
        "Shell integration",
        "Lets zsh, bash and fish report status and folder.",
        "osc 133 prompt",
        Switch,
    ),
    d(
        "advanced.diagnostics",
        Advanced,
        "Performance diagnostics",
        "Show the overlay with frame times and memory (⌥⌘D).",
        "fps debug",
        Switch,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    /// Every key in the file has a descriptor, and every descriptor names a real key.
    #[test]
    fn descriptors_cover_every_setting() {
        let value = serde_json::to_value(Settings::new()).unwrap();
        let mut keys = Vec::new();
        for (section, fields) in value.as_object().unwrap() {
            if let Some(fields) = fields.as_object() {
                keys.extend(fields.keys().map(|k| format!("{section}.{k}")));
            }
        }
        for key in &keys {
            assert!(SettingDescriptor::find(key).is_some(), "no descriptor for {key}");
        }
        for d in DESCRIPTORS {
            assert!(
                keys.iter().any(|k| k == d.path),
                "descriptor {} has no setting",
                d.path
            );
        }
    }

    #[test]
    fn choice_values_are_valid_in_the_file() {
        for d in DESCRIPTORS {
            let Control::Choice(options) = d.control else {
                continue;
            };
            let (section, key) = d.path.split_once('.').unwrap();
            for (value, _) in options {
                let v: serde_json::Value = value
                    .parse::<u64>()
                    .map(serde_json::Value::from)
                    .unwrap_or_else(|_| serde_json::Value::from(*value));
                let doc = serde_json::json!({ section: { key: v } });
                assert!(
                    serde_json::from_value::<Settings>(doc).is_ok(),
                    "{} accepts no {value}",
                    d.path
                );
            }
        }
    }

    #[test]
    fn search_matches_labels_and_keywords() {
        let hits: Vec<_> = DESCRIPTORS.iter().filter(|d| d.matches("zoom")).collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "appearance.fontSize");
        assert_eq!(
            DESCRIPTORS.iter().filter(|d| d.matches("")).count(),
            DESCRIPTORS.len()
        );
        assert!(DESCRIPTORS.iter().any(|d| d.matches("HOVER")));
    }
}
