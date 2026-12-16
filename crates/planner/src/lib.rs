//! Story decisions shared by the rule-based and agent planners.
pub const STRATEGIES: [&str; 5] = [
    "hook_first_fast",
    "story_arc",
    "problem_solution_demo",
    "teaser_15s",
    "style_match",
];
#[test]
fn every_strategy_is_in_the_spec_schema() {
    let schema = include_str!("../../../templates/editplan.schema.json");
    for id in STRATEGIES {
        assert!(schema.contains(&format!("\"{id}\"")));
    }
}

mod model;
pub use model::*;
mod validation;
pub use validation::PlanIssue;
mod rules;
pub use rules::{Brief, MIN_DIVERSITY, MissingShot, diversity, plan_versions, script_from_footage};
pub mod agent;

mod creative;
mod inputs;
pub mod review;
pub use creative::*;
pub use inputs::Inputs;
mod hooks;
pub use hooks::{Hook, hooks};
mod text;
pub use text::bounded_text;
