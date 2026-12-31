pub mod buffer;
pub mod config;
pub mod dap;
pub mod file_tree;
pub mod git;
pub mod language;
pub mod plugin;
pub mod remote;
pub mod search;
pub mod theme;
pub mod toolchain;
pub mod tricks;

pub use buffer::{
    Cursor, CursorDirection, FileEncoding, LineEnding, SearchMatch, TextBuffer, LARGE_FILE_BYTES,
    LARGE_FILE_LINES,
};
pub use config::{AutoSaveMode, RideConfig};
pub use dap::{
    Breakpoint, BreakpointManager, DapClient, DapEvent, Scope, SourceBreakpoint, StackFrame,
    Variable,
};
pub use file_tree::{FileEntry, FileTree};
pub use git::{
    blame_line, checkout_branch, commit, diff_file, discard_file, file_line_diffs, list_branches,
    stage_all, stage_file, unstage_file, BlameInfo, GitFileState, GitStatus, LineDiffKind,
};
pub use language::Language;
pub use plugin::{
    CommandOutput, LoadedPlugin, PluginCommand, PluginKeybinding, PluginLanguage, PluginLspServer,
    PluginManager, PluginManifest, PluginRegistry, PluginRegistryEntry, PluginTheme,
    PLUGIN_MANIFEST_FILE,
};
pub use remote::{shell_quote, RemoteEntry, RemoteWorkspace, SshTarget};
pub use search::{
    replace_in_workspace, search_workspace, search_workspace_with_options, FileReplaceSummary,
    ReplaceReport, SearchOptions, WorkspaceMatch,
};
pub use theme::{Color, SyntaxColors, Theme, UiColors};
pub use toolchain::{ToolKind, ToolSpec, ToolStatus, ToolchainManager};
pub use tricks::{
    expand_html_completion, is_void_html_tag, resolve_file_link, try_expand_on_enter,
    try_expand_on_tab, ResolvedLink, SnippetExpansion,
};
