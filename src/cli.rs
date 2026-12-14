use crate::plan::{Command, Op, Opts, Scope, Step};
use std::collections::BTreeSet;

#[derive(Default)]
struct Raw {
    ops: BTreeSet<Op>,
    info: bool,
    scoped: bool,
    targets: Vec<String>,
}

impl Raw {
    fn finish(self, out: &mut Vec<Step>) -> Result<(), String> {
        let Raw { mut ops, info, scoped, targets } = self;
        let info_only = info && !ops.is_empty();
        if info && ops.is_empty() {
            ops.insert(Op::Info);
        }
        if ops.is_empty() {
            return Err("targets given without an operation".into());
        }
        if scoped && !ops.contains(&Op::Sync) {
            return Err("-R only makes sense together with -s".into());
        }
        if ops.len() == 1 && ops.contains(&Op::Sync) && !scoped && !targets.is_empty() {
            return Err("sync takes no targets; use -sR @all or -sR @multilib".into());
        }
        let scope = if !scoped {
            Scope::Main
        } else if targets.iter().any(|t| t == "@all") {
            Scope::All
        } else if targets.iter().any(|t| t == "@multilib") {
            Scope::Multilib
        } else {
            Scope::Main
        };
        for op in ops {
            let t = match op {
                Op::Sync => Vec::new(),
                Op::Update if targets.is_empty() => vec!["@all".to_string()],
                _ => targets.clone(),
            };
            if op.needs_targets() && t.is_empty() {
                return Err(format!("{} needs at least one target", op.name()));
            }
            out.push(Step { op, targets: t, info_only, scope });
        }
        Ok(())
    }
}

enum Flow {
    Consumed,
    Exit(Command),
    Pass,
}

fn common(args: &[String], i: &mut usize, opts: &mut Opts) -> Result<Flow, String> {
    match args[*i].as_str() {
        "--about" => Ok(Flow::Exit(Command::About)),
        "--help" | "-h" => Ok(Flow::Exit(Command::Help)),
        "--version" | "-V" => Ok(Flow::Exit(Command::Version)),
        "-KG" | "--keep-going" => {
            opts.keep_going = true;
            Ok(Flow::Consumed)
        }
        "--dry-run" => {
            opts.dry_run = true;
            Ok(Flow::Consumed)
        }
        "-y" | "--yes" => {
            opts.yes = true;
            Ok(Flow::Consumed)
        }
        "--jobs" => {
            *i += 1;
            let n = args
                .get(*i)
                .ok_or("--jobs needs a number")?
                .parse::<usize>()
                .map_err(|_| "--jobs needs a positive number".to_string())?;
            if n == 0 {
                return Err("--jobs needs a positive number".into());
            }
            opts.jobs = Some(n);
            Ok(Flow::Consumed)
        }
        "--root" => {
            *i += 1;
            let p = args.get(*i).ok_or("--root needs a directory")?;
            opts.root = Some(p.clone());
            Ok(Flow::Consumed)
        }
        "--dbpath" => {
            *i += 1;
            let p = args.get(*i).ok_or("--dbpath needs a directory")?;
            opts.dbpath = Some(p.clone());
            Ok(Flow::Consumed)
        }
        s if s.starts_with("--") => Err(format!("unknown option {s}")),
        _ => Ok(Flow::Pass),
    }
}

fn op_word(s: &str) -> Option<Op> {
    Some(match s {
        "install" => Op::Install,
        "remove" => Op::Remove,
        "update" => Op::Update,
        "sync" => Op::Sync,
        "search" => Op::Search,
        "query" => Op::Query,
        "clean" => Op::Clean,
        "orphans" => Op::Orphans,
        "deps" => Op::Deps,
        "why" => Op::Why,
        "info" => Op::Info,
        _ => return None,
    })
}

fn flag_op(c: char) -> Option<Op> {
    Some(match c {
        'I' => Op::Install,
        'r' => Op::Remove,
        'u' => Op::Update,
        's' => Op::Sync,
        'S' => Op::Search,
        'q' => Op::Query,
        'c' => Op::Clean,
        'o' => Op::Orphans,
        'd' => Op::Deps,
        'w' => Op::Why,
        _ => return None,
    })
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    match args.first() {
        None => Ok(Command::Help),
        Some(a) if a.starts_with('-') && a.len() > 1 => parse_flags(args),
        Some(_) => parse_words(args),
    }
}

fn parse_words(args: &[String]) -> Result<Command, String> {
    let mut opts = Opts::default();
    let mut steps = Vec::new();
    let mut cur: Option<Raw> = None;
    let mut pending_info = false;
    let mut i = 0;
    while i < args.len() {
        match common(args, &mut i, &mut opts)? {
            Flow::Exit(c) => return Ok(c),
            Flow::Consumed => {}
            Flow::Pass => {
                let a = args[i].as_str();
                if a.starts_with('-') && a.len() > 1 {
                    return Err(format!("{a}: flags can't be mixed into word syntax (RV-1)"));
                }
                if let Some(op) = op_word(a) {
                    if let Some(r) = cur.take() {
                        r.finish(&mut steps)?;
                    }
                    let next_is_op = args.get(i + 1).map_or(false, |n| op_word(n).is_some());
                    if op == Op::Info && next_is_op {
                        pending_info = true;
                    } else {
                        let mut raw = Raw::default();
                        raw.ops.insert(op);
                        raw.info = std::mem::take(&mut pending_info);
                        raw.scoped = op == Op::Sync;
                        cur = Some(raw);
                    }
                } else {
                    match cur.as_mut() {
                        Some(r) => r.targets.push(a.to_string()),
                        None => return Err(format!("{a}: target before any operation")),
                    }
                }
            }
        }
        i += 1;
    }
    if let Some(r) = cur.take() {
        r.finish(&mut steps)?;
    }
    Ok(Command::Run(steps, opts))
}

fn parse_flags(args: &[String]) -> Result<Command, String> {
    let mut opts = Opts::default();
    let mut steps = Vec::new();
    let mut cur: Option<Raw> = None;
    let mut i = 0;
    while i < args.len() {
        match common(args, &mut i, &mut opts)? {
            Flow::Exit(c) => return Ok(c),
            Flow::Consumed => {}
            Flow::Pass => {
                let a = args[i].as_str();
                if a.starts_with('-') && a.len() > 1 {
                    if let Some(r) = cur.take() {
                        r.finish(&mut steps)?;
                    }
                    let mut raw = Raw::default();
                    for c in a[1..].chars() {
                        match c {
                            'i' => raw.info = true,
                            'R' => raw.scoped = true,
                            _ => match flag_op(c) {
                                Some(op) => {
                                    raw.ops.insert(op);
                                }
                                None => return Err(format!("unknown flag -{c} in {a}")),
                            },
                        }
                    }
                    cur = Some(raw);
                } else if op_word(a).is_some() {
                    return Err(format!("{a}: words can't be mixed into flag syntax (RV-2)"));
                } else {
                    match cur.as_mut() {
                        Some(r) => r.targets.push(a.to_string()),
                        None => return Err(format!("{a}: target before any operation")),
                    }
                }
            }
        }
        i += 1;
    }
    if let Some(r) = cur.take() {
        r.finish(&mut steps)?;
    }
    Ok(Command::Run(steps, opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str) -> Result<(Vec<Step>, Opts), String> {
        let args: Vec<String> = s.split_whitespace().map(String::from).collect();
        match parse(&args)? {
            Command::Run(st, o) => Ok((st, o)),
            _ => Err("not a run".into()),
        }
    }

    fn ops(steps: &[Step]) -> Vec<(Op, Vec<&str>)> {
        steps
            .iter()
            .map(|s| (s.op, s.targets.iter().map(String::as_str).collect()))
            .collect()
    }

    #[test]
    fn rv1_chain() {
        let (s, _) = run("install firefox update @all remove chromium").unwrap();
        assert_eq!(
            ops(&s),
            vec![
                (Op::Install, vec!["firefox"]),
                (Op::Update, vec!["@all"]),
                (Op::Remove, vec!["chromium"]),
            ]
        );
    }

    #[test]
    fn rv2_chain() {
        let (s, _) = run("-I firefox -u @all -r chromium").unwrap();
        assert_eq!(
            ops(&s),
            vec![
                (Op::Install, vec!["firefox"]),
                (Op::Update, vec!["@all"]),
                (Op::Remove, vec!["chromium"]),
            ]
        );
    }

    #[test]
    fn rv2_cluster_info_update() {
        let (s, _) = run("-ius @all").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].op, Op::Sync);
        assert_eq!(s[1].op, Op::Update);
        assert!(s.iter().all(|x| x.info_only));
    }

    #[test]
    fn cluster_order_is_canonical() {
        let (a, _) = run("-us @all").unwrap();
        let (b, _) = run("-su @all").unwrap();
        assert_eq!(a, b);
        assert_eq!(a[0].op, Op::Sync);
    }

    #[test]
    fn sync_scopes() {
        assert_eq!(run("-s").unwrap().0[0].scope, Scope::Main);
        assert_eq!(run("-sR @all").unwrap().0[0].scope, Scope::All);
        assert_eq!(run("-sR @multilib").unwrap().0[0].scope, Scope::Multilib);
        assert_eq!(run("sync @multilib").unwrap().0[0].scope, Scope::Multilib);
        assert_eq!(run("sync").unwrap().0[0].scope, Scope::Main);
    }

    #[test]
    fn keep_going_flag() {
        assert!(run("-I firefox -KG -u @all").unwrap().1.keep_going);
        assert!(run("install firefox --keep-going").unwrap().1.keep_going);
        assert!(!run("-I firefox").unwrap().1.keep_going);
    }

    #[test]
    fn search_flag_is_capital_s() {
        let (s, _) = run("-S firefox").unwrap();
        assert_eq!(s[0].op, Op::Search);
        assert!(run("-f firefox").is_err());
        let (s, _) = run("-sS firefox").unwrap();
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn root_flag() {
        let (_, o) = run("-I firefox --root /tmp/r --dbpath /tmp/r/db").unwrap();
        assert_eq!(o.root.as_deref(), Some("/tmp/r"));
        assert!(run("-I firefox --root").is_err());
    }

    #[test]
    fn dbpath_flag() {
        let (_, o) = run("-I firefox --dbpath /tmp/db").unwrap();
        assert_eq!(o.dbpath.as_deref(), Some("/tmp/db"));
        assert!(run("-I firefox --dbpath").is_err());
    }

    #[test]
    fn info_alone_is_package_info() {
        let (s, _) = run("-i firefox").unwrap();
        assert_eq!(s[0].op, Op::Info);
        assert!(!s[0].info_only);
        let (s, _) = run("info update @all").unwrap();
        assert_eq!(s[0].op, Op::Update);
        assert!(s[0].info_only);
    }

    #[test]
    fn rejects_mixing_and_bad_input() {
        assert!(run("install firefox -u @all").is_err());
        assert!(run("-I firefox update @all").is_err());
        assert!(run("-I").is_err());
        assert!(run("-sR").is_ok());
        assert!(run("-R firefox").is_err());
        assert!(run("-s firefox").is_err());
        assert!(run("-z").is_err());
    }
}
