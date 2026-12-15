fn main() {
    println!(
        "{}",
        serde_json::to_string_pretty(&style_lib::StyleCard::schema()).unwrap()
    );
}
