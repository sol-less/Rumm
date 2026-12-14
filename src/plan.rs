#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Op {
    Sync,
    Update,
    Install,
    Remove,
    Search,
    Query,
    Clean,
    Orphans,
    Deps,
    Why,
    Info,
}

impl Op {
    pub fn name(self) -> &'static str {
        match self {
            Op::Sync => "sync",
            Op::Update => "update",
            Op::Install => "install",
            Op::Remove => "remove",
            Op::Search => "search",
            Op::Query => "query",
            Op::Clean => "clean",
            Op::Orphans => "orphans",
            Op::Deps => "deps",
            Op::Why => "why",
            Op::Info => "info",
        }
    }

    pub fn mutates(self) -> bool {
        matches!(self, Op::Sync | Op::Update | Op::Install | Op::Remove | Op::Clean)
    }

    pub fn needs_targets(self) -> bool {
        matches!(
            self,
            Op::Install | Op::Remove | Op::Search | Op::Deps | Op::Why | Op::Info
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Main,
    All,
    Multilib,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::Main => "main",
            Scope::All => "all repos",
            Scope::Multilib => "multilib",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub op: Op,
    pub targets: Vec<String>,
    pub info_only: bool,
    pub scope: Scope,
}

#[derive(Debug, Default, Clone)]
pub struct Opts {
    pub dry_run: bool,
    pub keep_going: bool,
    pub yes: bool,
    pub jobs: Option<usize>,
    pub dbpath: Option<String>,
    pub root: Option<String>,
}

pub enum Command {
    Run(Vec<Step>, Opts),
    About,
    Help,
    Version,
}
