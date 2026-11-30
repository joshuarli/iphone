//! Help rendered from the command specs, never from hand-written command lists.

use crate::cli::command::{self, BIN, CommandId, CommandSpec, EXIT_CODES, OptionSpec, PositionalSpec};
use crate::cli::version::FOOTER;

pub fn render(spec: &CommandSpec, path: &[&str], terminal: bool) -> String {
    if spec.id == CommandId::Root {
        render_root(spec, terminal)
    } else {
        render_page(spec, path)
    }
}

fn render_root(spec: &CommandSpec, terminal: bool) -> String {
    let mut out = format!("{}\n\nUsage: {}\n\nCommon options:\n", spec.about, command::usage(spec, &[]));
    out.push_str(&option_lines(spec.options.iter()));
    out.push_str("\nCommands:\n");
    for subcommand in &spec.subcommands {
        push_block(&mut out, subcommand, &mut Vec::new(), 1);
    }
    out.push_str("\nExamples:\n");
    let mut seen = std::collections::BTreeSet::new();
    push_examples(&mut out, spec, &mut seen);
    out.push('\n');
    out.push_str(EXIT_CODES);
    out.push('\n');
    if terminal {
        out.push('\n');
        out.push_str(FOOTER);
        out.push('\n');
    }
    out
}

fn render_page(spec: &CommandSpec, path: &[&str]) -> String {
    let mut out = format!("{}\n\nUsage: {}\n", spec.about, command::usage(spec, path));
    if !spec.positionals.is_empty() {
        out.push_str("\nArguments:\n");
        for positional in &spec.positionals {
            out.push_str(&format!("  {}\n", positional_line(positional)));
        }
    }
    if spec.local_options().next().is_some() {
        out.push_str("\nOptions:\n");
        out.push_str(&option_lines(spec.local_options()));
    }
    if spec.inherited_options().next().is_some() {
        out.push_str("\nCommon options:\n");
        out.push_str(&option_lines(spec.inherited_options()));
    }
    if !spec.subcommands.is_empty() {
        out.push_str("\nCommands:\n");
        for subcommand in &spec.subcommands {
            out.push_str(&format!("  {:<10} {}\n", subcommand.name, subcommand.about));
        }
    }
    out.push_str("\nExamples:\n");
    out.push_str(&example_lines(spec.examples));
    out.push_str(&format!("\nSee `{BIN} --help` for the complete reference.\n"));
    out
}

fn push_examples(out: &mut String, spec: &CommandSpec, seen: &mut std::collections::BTreeSet<&'static str>) {
    for example in spec.examples {
        if seen.insert(*example) {
            out.push_str(&format!("  {example}\n"));
        }
    }
    for subcommand in &spec.subcommands {
        push_examples(out, subcommand, seen);
    }
}

fn push_block(out: &mut String, spec: &CommandSpec, path: &mut Vec<&'static str>, depth: usize) {
    let pad = "  ".repeat(depth);
    path.push(spec.name);
    out.push_str(&format!("{pad}{}\n", spec.name));
    out.push_str(&format!("{pad}  {}\n", spec.about));
    out.push_str(&format!("{pad}  Usage: {}\n", command::usage(spec, path)));
    if !spec.positionals.is_empty() {
        out.push_str(&format!("{pad}  Arguments:\n"));
        for positional in &spec.positionals {
            out.push_str(&format!("{pad}    {}\n", positional_line(positional)));
        }
    }
    if spec.local_options().next().is_some() {
        out.push_str(&format!("{pad}  Options:\n"));
        for option in spec.local_options() {
            out.push_str(&format!("{pad}    {}\n", option_line(option)));
        }
    }
    for subcommand in &spec.subcommands {
        push_block(out, subcommand, path, depth + 2);
    }
    if let Some(example) = spec.examples.first() {
        out.push_str(&format!("{pad}  Example: {example}\n"));
    }
    path.pop();
}

fn example_lines(examples: &[&str]) -> String {
    examples
        .iter()
        .map(|example| format!("  {example}\n"))
        .collect()
}

fn option_lines<'a>(options: impl IntoIterator<Item = &'a OptionSpec>) -> String {
    options
        .into_iter()
        .map(|option| format!("  {}\n", option_line(option)))
        .collect()
}

pub fn option_line(option: &OptionSpec) -> String {
    let mut line = command::option_label(option);
    line.push_str("  ");
    line.push_str(option.help);
    if option.repeatable {
        line.push_str(" (repeatable)");
    }
    if let Some(default) = option.default {
        line.push_str(&format!(" [default: {default}]"));
    }
    if let Some(env) = option.env {
        line.push_str(&format!(" [env: {env}]"));
    }
    line
}

pub fn positional_line(positional: &PositionalSpec) -> String {
    let mut line = command::positional_label(positional);
    line.push_str("  ");
    line.push_str(positional.help);
    line.push_str(if positional.required {
        " (required)"
    } else {
        " (optional)"
    });
    if positional.repeatable {
        line.push_str(" (repeatable)");
    }
    line
}
