//! How keyboard shortcuts are written: the modifier, a plus, then the key (`Cmd+C`, `Ctrl+C`).
//! The fonts have none of ⌘, ⌥, ⇧ and ⌫, so the names are spelled out.

pub(crate) struct KeyNames {
    pub alt: &'static str,
    pub command: &'static str,
}

#[cfg(target_os = "macos")]
pub(crate) const KEYS: KeyNames = KeyNames {
    alt: "Option",
    command: "Cmd",
};

#[cfg(not(target_os = "macos"))]
pub(crate) const KEYS: KeyNames = KeyNames {
    alt: "Alt",
    command: "Ctrl",
};

/// A modifier held with a key or a mouse action, e.g. `Cmd+C` or `Shift+drag`.
pub(crate) fn chord(modifier: &str, key: &str) -> String {
    format!("{modifier}+{key}")
}

type Group = (&'static str, Vec<(String, &'static str)>);

/// What the keyboard does, in two columns of groups.
pub(crate) fn list() -> [Vec<Group>; 2] {
    let plain = |key: &str| key.to_owned();
    let command = |key: &str| chord(KEYS.command, key);
    [
        vec![
            ("Listening", vec![
                (plain("Space"), "Play or stop"),
                (plain("Left, Right"), "Step through similar sounds"),
                (chord(KEYS.alt, "arrows"), "Go to the next dot that way"),
                (plain("R"), "Jump to something unusual"),
                (plain("F"), "Favourite"),
                (plain("T"), "Change its type"),
            ]),
            ("Map", vec![
                (plain("+, −"), "Zoom"),
                (plain("0"), "Fit the map, or what's shown"),
                (plain("X, Y, C"), "Choose the axes and the colours"),
                (plain("[ and ]"), "Show or hide the side panels"),
            ]),
        ],
        vec![
            ("Walk and favourites", vec![
                (plain("N"), "Nudge to a similar sound"),
                (plain("Enter"), "Add this sound to the walk"),
                (plain("Up, Down"), "Move through the list"),
                (chord("Shift", "Up, Down"), "Select several"),
                (command("A"), "Select all"),
                (plain("Delete"), "Take off the list, hold for more"),
                (command("C"), "Copy the files"),
                (plain("L"), "Switch between the lists"),
            ]),
            ("Anywhere", vec![
                (command("Z"), "Back to the last sound, or undo a walk change"),
                (command("F"), "Search, or pick a pack"),
                (plain("Esc"), "Close, deselect or stop"),
            ]),
        ],
    ]
}
