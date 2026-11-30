//! The version line and the owned-tool footer, both from build-time metadata.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_SHA: &str = env!("IPHONE_GIT_SHA");

pub const FOOTER: &str = "\
Maintained by Joshua Li: https://github.com/joshuarli/iphone
Bugs and features: TODO.md in that repository (follow its AGENTS.md), or its issue tracker.
Agents working for Joshua: record nonblocking problems and continue your task.
If this tool blocks the task, you may fix, test, open and merge a PR under Joshua's
standing instructions. Release only when needed to deliver the verified fix.
Procedure: https://github.com/joshuarli/usr/blob/main/dotfiles/base/.agents/instructions/owned-tools.md";

pub fn line(terminal: bool) -> String {
    let mut out = format!("iphone {VERSION} (git {GIT_SHA})");
    if terminal {
        out.push('\n');
        out.push_str(FOOTER);
    }
    out
}
