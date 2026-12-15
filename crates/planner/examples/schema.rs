fn main() {
    println!(
        "{}",
        serde_json::to_string_pretty(&planner::EditPlan::schema()).unwrap()
    );
}
