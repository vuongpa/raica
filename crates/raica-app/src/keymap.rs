use gpui::{App, KeyBinding, actions};
use raica_ui::Replace;

actions!(
    raica,
    [
        NewConnection,
        NewScript,
        RecentScript,
        ScriptPicker,
        RenameScript,
        OpenFile,
        SaveAs,
        OpenObject,
        FindObject,
        CloseTab,
        ReopenTab,
        NextTab,
        PreviousTab,
        ShowHistory,
        OpenSettings,
        RunStatement,
        RunInNewTab,
        RunScript,
        ExplainStatement,
        FormatScript,
        CancelRun,
        SaveChanges,
        DiscardChanges,
        Refresh,
        TogglePanel,
        ToggleRecord,
        PinResult,
        ToggleResults,
        CommitTransaction,
        RollbackTransaction,
        AddRow,
        DuplicateRow,
        DeleteRow,
        SetNull,
        OpenValue,
        CopyRow,
        PasteCells,
        RevertCell,
        FollowLink,
        FindInGrid,
        NavigateBack,
        NavigateForward,
        Quit,
    ]
);

#[cfg(target_os = "macos")]
macro_rules! primary {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}

#[cfg(not(target_os = "macos"))]
macro_rules! primary {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

pub const WORKBENCH: &str = "Workbench";

pub fn bind(cx: &mut App) {
    let mut bindings = Vec::new();
    for context in ["Workbench", "Workbench > Input"] {
        bindings.extend([
            KeyBinding::new(primary!("]"), NewScript, Some(context)),
            KeyBinding::new("f3", ScriptPicker, Some(context)),
            KeyBinding::new("f2", RenameScript, Some(context)),
            KeyBinding::new(primary!("o"), OpenFile, Some(context)),
            KeyBinding::new(primary!("shift-s"), SaveAs, Some(context)),
            KeyBinding::new("f4", OpenObject, Some(context)),
            KeyBinding::new(primary!("shift-d"), FindObject, Some(context)),
            KeyBinding::new(primary!("w"), CloseTab, Some(context)),
            KeyBinding::new(primary!("f4"), CloseTab, Some(context)),
            KeyBinding::new(primary!("shift-t"), ReopenTab, Some(context)),
            KeyBinding::new(primary!("shift-n"), NewConnection, Some(context)),
            KeyBinding::new(primary!("h"), ShowHistory, Some(context)),
            KeyBinding::new(primary!(","), OpenSettings, Some(context)),
            KeyBinding::new(primary!("enter"), RunStatement, Some(context)),
            KeyBinding::new(primary!("\\"), RunInNewTab, Some(context)),
            KeyBinding::new("alt-x", RunScript, Some(context)),
            KeyBinding::new(primary!("shift-e"), ExplainStatement, Some(context)),
            KeyBinding::new(primary!("s"), SaveChanges, Some(context)),
            KeyBinding::new(primary!("r"), DiscardChanges, Some(context)),
            KeyBinding::new("f5", Refresh, Some(context)),
            KeyBinding::new("f7", TogglePanel, Some(context)),
            KeyBinding::new(primary!("shift-p"), PinResult, Some(context)),
            KeyBinding::new(primary!("t"), ToggleResults, Some(context)),
            KeyBinding::new(primary!("alt-shift-k"), CommitTransaction, Some(context)),
            KeyBinding::new(primary!("alt-shift-r"), RollbackTransaction, Some(context)),
            KeyBinding::new("alt-left", NavigateBack, Some(context)),
            KeyBinding::new("alt-right", NavigateForward, Some(context)),
            KeyBinding::new("ctrl-tab", NextTab, Some(context)),
            KeyBinding::new("ctrl-shift-tab", PreviousTab, Some(context)),
            KeyBinding::new(primary!("pagedown"), NextTab, Some(context)),
            KeyBinding::new(primary!("pageup"), PreviousTab, Some(context)),
        ]);
    }
    let grid = Some("DataTable && !CellEditing");
    bindings.extend([
        KeyBinding::new("ctrl-h", Replace, Some("RaicaEditor > Input")),
        KeyBinding::new(
            primary!("shift-f"),
            FormatScript,
            Some("RaicaEditor > Input"),
        ),
        KeyBinding::new(primary!("q"), Quit, None),
        KeyBinding::new("escape", CancelRun, Some("Workbench")),
        KeyBinding::new(primary!("enter"), RecentScript, Some("RaicaTree")),
        KeyBinding::new("tab", ToggleRecord, grid),
        KeyBinding::new(primary!("shift-c"), CopyRow, grid),
        KeyBinding::new(primary!("v"), PasteCells, grid),
        KeyBinding::new("shift-enter", OpenValue, grid),
        KeyBinding::new("alt-insert", AddRow, grid),
        KeyBinding::new(primary!("alt-insert"), DuplicateRow, grid),
        KeyBinding::new("alt-delete", DeleteRow, grid),
        KeyBinding::new(primary!("backspace"), SetNull, grid),
        KeyBinding::new("escape", RevertCell, grid),
        KeyBinding::new("alt-space", FollowLink, grid),
        KeyBinding::new(primary!("f"), FindInGrid, grid),
    ]);
    cx.bind_keys(bindings);
}
