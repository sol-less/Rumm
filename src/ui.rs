use crate::plan::{Op, Step};
use std::io::IsTerminal;

fn color() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

fn paint(code: &str, s: &str) -> String {
    if color() {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

fn links() -> bool {
    color() && std::env::var("TERM").map_or(true, |t| t != "dumb")
}

pub fn link(url: &str, text: &str) -> String {
    if links() {
        format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
    } else {
        text.to_string()
    }
}

pub fn pkg(name: &str) -> String {
    let safe = !name.starts_with('@')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    if safe {
        let q = name.replace('+', "%2B");
        link(&format!("https://archlinux.org/packages/?q={q}"), name)
    } else {
        name.to_string()
    }
}

pub fn describe(step: &Step) -> String {
    let mut s = step.op.name().to_string();
    if step.op == Op::Sync {
        s.push_str(&format!(" [{}]", step.scope.name()));
    }
    if !step.targets.is_empty() {
        s.push(' ');
        let names: Vec<String> = step.targets.iter().map(|t| pkg(t)).collect();
        s.push_str(&names.join(" "));
    }
    if step.info_only {
        s.push_str(" (info only)");
    }
    s
}

pub fn start(n: usize, total: usize, step: &Step) {
    println!(
        "{} {}",
        paint("1;35", &format!("[{n}/{total}]")),
        paint("1", &describe(step))
    );
}

pub fn would(step: &Step) {
    println!("      {} {}", paint("36", "dry-run:"), describe(step));
}

pub fn fail(step: &Step, err: &str) {
    eprintln!("      {} {}: {}", paint("1;31", "failed:"), describe(step), err);
}

pub fn progress(msg: &str) {
    println!("      {}", paint("2", msg));
}

pub fn field(label: &str, value: &str) {
    println!("{} : {}", paint("1", &format!("{label:<15}")), value);
}

pub fn pkg_line(repo: &str, name: &str, version: &str, tag: &str, desc: Option<&str>) {
    println!(
        "{}/{} {}{}",
        paint("1;35", repo),
        paint("1", &pkg(name)),
        paint("32", version),
        if tag.is_empty() { String::new() } else { format!(" {}", paint("36", tag)) }
    );
    if let Some(d) = desc {
        println!("    {d}");
    }
}

pub fn note(msg: &str) {
    println!("{} {}", paint("33", "::"), msg);
}

pub fn summary(done: usize, failed: usize, skipped: usize) {
    let line = format!("{done} done, {failed} failed, {skipped} skipped");
    if failed == 0 {
        println!("{}", paint("1;32", &line));
    } else {
        println!("{}", paint("1;31", &line));
    }
}

pub fn version() {
    println!("rumm {}", env!("CARGO_PKG_VERSION"));
}

pub fn about() {
    println!("{}", paint("1;35", "  RUMM"));
    println!("  Rust-based Unimaginably-fast Multilib Manager");
    println!("  {}", paint("2", "(a made-up abbreviation, but we stand by it)"));
}

pub fn help() {
    println!(
        "rumm - pacman-style package manager in Rust

RV-1 (words):   rumm install firefox update @all remove chromium
RV-2 (flags):   rumm -I firefox -u @all -r chromium

operations (word / flag):
  install  -I    install packages
  remove   -r    remove packages
  update   -u    update packages (default target @all)
  sync     -s    sync main repo; with -sR / sync: @all or @multilib
  info     -i    package info, or modifier: show plan only
  search   -S    search packages (regex, all terms must match)
  query    -q    query installed packages
  clean    -c    clean cache
  orphans  -o    orphaned packages
  deps     -d    dependency tree
  why      -w    why a package is installed

options:
  -KG, --keep-going   keep running the chain after a failed action
  --dry-run           plan only (currently always on)
  -y, --yes           assume yes
  --jobs N            parallel jobs
  --dbpath DIR        pacman db directory (default /var/lib/pacman)
  --root DIR          install root (use with --dbpath for a sandbox)
  --about  --version  --help

clusters (RV-2): -ius @all = sync + update, info only"
    );
}
