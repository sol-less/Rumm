use crate::exec::Backend;
use crate::plan::{Op, Opts, Scope, Step};
use crate::ui;
use alpm::{Alpm, DownloadEvent, Event, Package, PackageOperation, PackageReason, TransFlag};
use alpm_utils::{alpm_with_conf, DbListExt};
use pacmanconf::Config;
use std::collections::HashSet;
use std::io::{self, BufRead, Write};

pub struct AlpmBackend {
    conf: Config,
    yes: bool,
}

fn repo_in_scope(name: &str, scope: Scope) -> bool {
    let main = ["core", "extra"]
        .iter()
        .any(|b| name == *b || name.starts_with(&format!("{b}-")));
    match scope {
        Scope::All => true,
        Scope::Main => main,
        Scope::Multilib => name.starts_with("multilib"),
    }
}

fn human(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GiB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.2} MiB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} KiB", b / 1024.0)
    }
}

fn callbacks(h: &Alpm) {
    h.set_dl_cb((), |name, ev, _| {
        if let DownloadEvent::Completed(_) = ev.event() {
            ui::progress(&format!("downloaded {name}"));
        }
    });
    h.set_event_cb((), |ev, _| match ev.event() {
        Event::RetrieveStart => ui::progress("retrieving packages"),
        Event::PackageOperationDone(e) => {
            let (verb, pkg) = match e.operation() {
                PackageOperation::Install(p) => ("installed", p),
                PackageOperation::Upgrade(_, p) => ("upgraded", p),
                PackageOperation::Reinstall(_, p) => ("reinstalled", p),
                PackageOperation::Downgrade(_, p) => ("downgraded", p),
                PackageOperation::Remove(p) => ("removed", p),
            };
            ui::progress(&format!("{verb} {} {}", pkg.name(), pkg.version()));
        }
        Event::ScriptletInfo(e) => print!("{}", e.line()),
        _ => {}
    });
}

fn find<'a>(h: &'a Alpm, name: &str) -> Option<&'a Package> {
    h.syncdbs()
        .find_target_satisfier(name)
        .or_else(|| h.localdb().pkg(name).ok())
}

fn orphan_names(h: &Alpm) -> Vec<String> {
    h.localdb()
        .pkgs()
        .iter()
        .filter(|p| {
            p.reason() == PackageReason::Depend
                && p.required_by().iter().next().is_none()
                && p.optional_for().iter().next().is_none()
        })
        .map(|p| p.name().to_string())
        .collect()
}

impl AlpmBackend {
    pub fn new(opts: &Opts) -> Result<Self, String> {
        let mut conf =
            Config::new().map_err(|e| format!("cannot read pacman configuration: {e}"))?;
        if let Some(r) = &opts.root {
            conf.root_dir = r.clone();
        }
        if let Some(d) = &opts.dbpath {
            conf.db_path = d.clone();
        }
        Ok(AlpmBackend { conf, yes: opts.yes })
    }

    fn open(&self, scope: Option<Scope>) -> Result<Alpm, String> {
        let mut conf = self.conf.clone();
        if let Some(s) = scope {
            conf.repos.retain(|r| repo_in_scope(&r.name, s));
        }
        let h = alpm_with_conf(&conf).map_err(|e| format!("cannot initialise libalpm: {e}"))?;
        callbacks(&h);
        Ok(h)
    }

    fn lock_hint(&self, msg: String) -> String {
        if msg.to_lowercase().contains("lock") {
            format!(
                "{msg} (if no other package manager is running, remove {}/db.lck)",
                self.conf.db_path.trim_end_matches('/')
            )
        } else {
            msg
        }
    }

    fn confirm(&self, prompt: &str) -> bool {
        if self.yes {
            return true;
        }
        print!(":: {prompt} [Y/n] ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        match io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => false,
            Ok(_) => matches!(line.trim().to_lowercase().as_str(), "" | "y" | "yes"),
        }
    }

    fn sync(&self, step: &Step) -> Result<(), String> {
        let mut h = self.open(Some(step.scope))?;
        let names: Vec<String> = h.syncdbs().iter().map(|d| d.name().to_string()).collect();
        if names.is_empty() {
            return Err(format!("no repositories in scope ({})", step.scope.name()));
        }
        if step.info_only {
            ui::progress(&format!("would sync: {}", names.join(", ")));
            return Ok(());
        }
        let updated = h
            .syncdbs_mut()
            .update(false)
            .map_err(|e| self.lock_hint(format!("failed to synchronize databases: {e}")))?;
        ui::progress(&format!(
            "{} ({})",
            names.join(", "),
            if updated { "updated" } else { "up to date" }
        ));
        Ok(())
    }

    fn transaction(&self, step: &Step) -> Result<(), String> {
        let mut h = self.open(None)?;
        let flags = if step.info_only { TransFlag::NO_LOCK } else { TransFlag::NONE };
        h.trans_init(flags)
            .map_err(|e| self.lock_hint(format!("cannot start transaction: {e}")))?;

        if step.op == Op::Remove {
            let mut names = Vec::new();
            for t in &step.targets {
                if t == "@orphans" {
                    names.extend(orphan_names(&h));
                } else {
                    names.push(t.clone());
                }
            }
            if names.is_empty() {
                ui::progress("nothing to remove");
                return Ok(());
            }
            for n in &names {
                let pkg = h
                    .localdb()
                    .pkg(n.as_str())
                    .map_err(|_| format!("target not found: {n}"))?;
                h.trans_remove_pkg(pkg)
                    .map_err(|e| format!("cannot remove {n}: {e}"))?;
            }
        } else {
            for t in step.targets.iter().filter(|t| *t != "@all") {
                let pkg = h
                    .syncdbs()
                    .find_target_satisfier(t.as_str())
                    .ok_or_else(|| format!("target not found: {t}"))?;
                h.trans_add_pkg(pkg)
                    .map_err(|e| format!("cannot add {t}: {}", e.error))?;
            }
            if step.op == Op::Update && step.targets.iter().any(|t| t == "@all") {
                h.sync_sysupgrade(false)
                    .map_err(|e| format!("cannot compute system upgrade: {e}"))?;
            }
        }

        h.trans_prepare().map_err(|e| {
            let mut msg = format!("failed to prepare transaction: {}", e.error());
            if let Some(alpm::PrepareData::UnsatisfiedDeps(list)) = e.data() {
                for m in list.iter() {
                    msg.push_str(&format!("\n      {} requires {}", m.target(), m.depend()));
                }
            }
            msg
        })?;

        let adds: Vec<&Package> = h.trans_add().iter().collect();
        let rems: Vec<&Package> = h.trans_remove().iter().collect();
        if adds.is_empty() && rems.is_empty() {
            ui::progress("there is nothing to do");
            return Ok(());
        }
        if !rems.is_empty() {
            println!(":: packages to remove ({})", rems.len());
            for p in &rems {
                ui::pkg_line("local", p.name(), &p.version().to_string(), "", None);
            }
        }
        if !adds.is_empty() {
            println!(":: packages to install ({})", adds.len());
            for p in &adds {
                let repo = p.db().map(|d| d.name()).unwrap_or("?");
                ui::pkg_line(repo, p.name(), &p.version().to_string(), "", None);
            }
            let dl: i64 = adds.iter().map(|p| p.download_size()).sum();
            let inst: i64 = adds.iter().map(|p| p.isize()).sum();
            ui::field("Download Size", &human(dl));
            ui::field("Installed Size", &human(inst));
        }
        if step.info_only {
            return Ok(());
        }
        if !self.confirm("Proceed with the transaction?") {
            return Err("aborted by user".into());
        }
        h.trans_commit()
            .map_err(|e| format!("failed to commit transaction: {}", e.error()))?;
        let _ = h.trans_release();
        Ok(())
    }

    fn search(&self, step: &Step) -> Result<(), String> {
        let h = self.open(None)?;
        let local = h.localdb();
        let terms: Vec<&str> = step.targets.iter().map(String::as_str).collect();
        let mut hits = 0;
        for db in h.syncdbs().iter() {
            let found = db
                .search(terms.iter().copied())
                .map_err(|e| format!("search failed in {}: {e}", db.name()))?;
            for pkg in found.iter() {
                hits += 1;
                let ver = pkg.version().to_string();
                let tag = match local.pkg(pkg.name()).ok().map(|p| p.version().to_string()) {
                    Some(v) if v == ver => "[installed]".to_string(),
                    Some(v) => format!("[installed: {v}]"),
                    None => String::new(),
                };
                ui::pkg_line(db.name(), pkg.name(), &ver, &tag, pkg.desc());
            }
        }
        if hits == 0 {
            return Err(format!("no packages match: {}", terms.join(" ")));
        }
        Ok(())
    }

    fn query(&self, step: &Step) -> Result<(), String> {
        let h = self.open(None)?;
        let local = h.localdb();
        if step.targets.is_empty() {
            let mut all: Vec<(String, String)> = local
                .pkgs()
                .iter()
                .map(|p| (p.name().to_string(), p.version().to_string()))
                .collect();
            all.sort();
            for (n, v) in all {
                ui::pkg_line("local", &n, &v, "", None);
            }
            return Ok(());
        }
        for t in &step.targets {
            let p = local
                .pkg(t.as_str())
                .map_err(|_| format!("package '{t}' was not found"))?;
            ui::pkg_line("local", p.name(), &p.version().to_string(), "", p.desc());
        }
        Ok(())
    }

    fn info(&self, step: &Step) -> Result<(), String> {
        let h = self.open(None)?;
        for t in &step.targets {
            let pkg = find(&h, t).ok_or_else(|| format!("package '{t}' was not found"))?;
            let repo = pkg.db().map(|d| d.name()).unwrap_or("local");
            let join = |items: Vec<String>| {
                if items.is_empty() { "None".to_string() } else { items.join("  ") }
            };
            ui::field("Repository", repo);
            ui::field("Name", pkg.name());
            ui::field("Version", &pkg.version().to_string());
            ui::field("Description", pkg.desc().unwrap_or("None"));
            ui::field("URL", pkg.url().unwrap_or("None"));
            ui::field("Licenses", &join(pkg.licenses().iter().map(|s| s.to_string()).collect()));
            ui::field("Depends On", &join(pkg.depends().iter().map(|d| d.to_string()).collect()));
            ui::field(
                "Optional Deps",
                &join(pkg.optdepends().iter().map(|d| d.to_string()).collect()),
            );
            if repo != "local" {
                ui::field("Download Size", &human(pkg.download_size()));
            }
            ui::field("Installed Size", &human(pkg.isize()));
            let installed = h.localdb().pkg(pkg.name()).ok();
            ui::field(
                "Installed",
                &match installed {
                    Some(p) => format!("yes ({})", p.version()),
                    None => "no".to_string(),
                },
            );
            println!();
        }
        Ok(())
    }

    fn deps(&self, step: &Step) -> Result<(), String> {
        let h = self.open(None)?;
        for t in &step.targets {
            let pkg = find(&h, t).ok_or_else(|| format!("package '{t}' was not found"))?;
            println!("{}", ui::pkg(pkg.name()));
            let mut seen = HashSet::new();
            seen.insert(pkg.name().to_string());
            tree(&h, pkg, 1, &mut seen);
        }
        Ok(())
    }

    fn why(&self, step: &Step) -> Result<(), String> {
        let h = self.open(None)?;
        for t in &step.targets {
            let pkg = h
                .localdb()
                .pkg(t.as_str())
                .map_err(|_| format!("'{t}' is not installed"))?;
            let how = match pkg.reason() {
                PackageReason::Explicit => "explicitly installed",
                PackageReason::Depend => "installed as a dependency",
            };
            println!("{}: {how}", ui::pkg(pkg.name()));
            let req: Vec<String> = pkg.required_by().iter().map(|s| s.to_string()).collect();
            let opt: Vec<String> = pkg.optional_for().iter().map(|s| s.to_string()).collect();
            if !req.is_empty() {
                println!("    required by: {}", req.join(" "));
            }
            if !opt.is_empty() {
                println!("    optional for: {}", opt.join(" "));
            }
        }
        Ok(())
    }

    fn orphans(&self) -> Result<(), String> {
        let h = self.open(None)?;
        let names = orphan_names(&h);
        if names.is_empty() {
            ui::progress("no orphans");
        }
        for n in names {
            if let Ok(p) = h.localdb().pkg(n.as_str()) {
                ui::pkg_line("local", p.name(), &p.version().to_string(), "", p.desc());
            }
        }
        Ok(())
    }
}

fn tree(h: &Alpm, pkg: &Package, depth: usize, seen: &mut HashSet<String>) {
    for dep in pkg.depends().iter() {
        let text = dep.to_string();
        let provider = h
            .syncdbs()
            .find_satisfier(text.as_str())
            .or_else(|| h.localdb().pkgs().find_satisfier(text.as_str()));
        let pad = "  ".repeat(depth);
        match provider {
            Some(p) => {
                let fresh = seen.insert(p.name().to_string());
                println!("{pad}{}{}", ui::pkg(p.name()), if fresh { "" } else { " (*)" });
                if fresh {
                    tree(h, p, depth + 1, seen);
                }
            }
            None => println!("{pad}{text} (unresolved)"),
        }
    }
}

impl Backend for AlpmBackend {
    fn mutates(&self) -> bool {
        true
    }

    fn owns_lock(&self) -> bool {
        true
    }

    fn run(&mut self, step: &Step) -> Result<(), String> {
        match step.op {
            Op::Sync => self.sync(step),
            Op::Update | Op::Install | Op::Remove => self.transaction(step),
            Op::Search => self.search(step),
            Op::Query => self.query(step),
            Op::Info => self.info(step),
            Op::Deps => self.deps(step),
            Op::Why => self.why(step),
            Op::Orphans => self.orphans(),
            Op::Clean => Err("clean is not implemented in the libalpm backend yet".into()),
        }
    }
}
