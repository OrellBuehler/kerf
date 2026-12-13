mod common;

use common::{shipped, solve, start, Scratch};
use kerf_evals::fixture::Media;
use kerf_evals::score::{score_task, Scored};
use kerf_evals::task::Assertion;

fn failures(scored: &Scored) -> Vec<String> {
    scored
        .outcomes
        .iter()
        .filter(|o| !o.ok)
        .map(|o| format!("{}: {}", o.kind, o.detail))
        .collect()
}

#[test]
fn every_shipped_task_fails_on_its_untouched_project() {
    let suite = shipped();
    for task in &suite.tasks {
        let scratch = Scratch::new(&task.id);
        let mut project = start(&suite, task, &scratch, Media::Declared).unwrap();
        let scored = score_task(&mut project, task, &scratch.path().join("out")).unwrap();
        assert!(
            !scored.passed(),
            "{} already passes before anything is done: {:#?}",
            task.id,
            scored.outcomes.iter().map(|o| &o.detail).collect::<Vec<_>>()
        );
    }
}

#[test]
fn every_shipped_task_has_a_solution_that_passes_everything_but_the_export() {
    let suite = shipped();
    for task in &suite.tasks {
        let scratch = Scratch::new(&task.id);
        let mut project = start(&suite, task, &scratch, Media::Declared).unwrap();
        solve(&mut project, task).unwrap_or_else(|e| panic!("{}: the solution failed: {e}", task.id));
        let scored = score_task(&mut project, task, &scratch.path().join("out")).unwrap();
        let wrong: Vec<String> = scored
            .outcomes
            .iter()
            .filter(|o| !o.ok && !matches!(o.spec, Assertion::Export { .. }))
            .map(|o| format!("{}: {}", o.kind, o.detail))
            .collect();
        assert!(wrong.is_empty(), "{}: {wrong:#?}", task.id);
        assert!(
            scored.outcomes.iter().any(|o| o.ok),
            "{}: nothing passed at all: {:?}",
            task.id,
            failures(&scored)
        );
    }
}

#[test]
fn every_shipped_task_names_a_solution_and_a_fixture_it_uses() {
    let suite = shipped();
    assert!(suite.tasks.len() >= 5, "the suite ships at least five tasks");
    for task in &suite.tasks {
        assert!(!suite.fixtures_of(task).is_empty(), "{} has no fixture", task.id);
        assert!(task.prompt.len() > 80, "{} has a thin prompt", task.id);
    }
}
