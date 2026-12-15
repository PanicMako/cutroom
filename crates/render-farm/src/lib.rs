//! Render scheduling. Each encoder also has its own worker pool.
pub fn concurrency(cores: usize) -> usize {
    (cores / 4).clamp(1, 4)
}
#[test]
fn reserves_cpu_for_interactive_work() {
    assert_eq!(concurrency(1), 1);
    assert_eq!(concurrency(12), 3);
    assert_eq!(concurrency(64), 4);
}
