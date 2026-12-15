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
mod rules;
pub use rules::{Brief, MIN_DIVERSITY, MissingShot, diversity, plan_versions, script_from_footage};
pub mod agent;
