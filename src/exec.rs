use crate::plan::Step;
use crate::ui;

pub trait Backend {
    fn run(&mut self, step: &Step) -> Result<(), String>;
    fn mutates(&self) -> bool {
        true
    }
    fn owns_lock(&self) -> bool {
        false
    }
}

pub struct DryRun;

impl Backend for DryRun {
    fn mutates(&self) -> bool {
        false
    }

    fn run(&mut self, step: &Step) -> Result<(), String> {
        ui::would(step);
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub done: usize,
    pub failed: usize,
    pub skipped: usize,
}

pub fn execute(steps: &[Step], keep_going: bool, backend: &mut dyn Backend) -> Report {
    let mut report = Report::default();
    let total = steps.len();
    for (n, step) in steps.iter().enumerate() {
        ui::start(n + 1, total, step);
        match backend.run(step) {
            Ok(()) => report.done += 1,
            Err(e) => {
                report.failed += 1;
                ui::fail(step, &e);
                if !keep_going {
                    report.skipped = total - n - 1;
                    break;
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Op, Scope};

    struct FailOn(Op);

    impl Backend for FailOn {
        fn run(&mut self, step: &Step) -> Result<(), String> {
            if step.op == self.0 {
                Err("boom".into())
            } else {
                Ok(())
            }
        }
    }

    fn steps() -> Vec<Step> {
        [Op::Install, Op::Update, Op::Remove]
            .into_iter()
            .map(|op| Step { op, targets: vec!["x".into()], info_only: false, scope: Scope::Main })
            .collect()
    }

    #[test]
    fn stops_on_failure_by_default() {
        let r = execute(&steps(), false, &mut FailOn(Op::Update));
        assert_eq!(r, Report { done: 1, failed: 1, skipped: 1 });
    }

    #[test]
    fn keep_going_continues() {
        let r = execute(&steps(), true, &mut FailOn(Op::Update));
        assert_eq!(r, Report { done: 2, failed: 1, skipped: 0 });
    }
}
