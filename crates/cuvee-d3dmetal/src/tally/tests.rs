use super::*;

#[test]
fn the_first_three_times_and_then_each_power_of_ten_are_told() {
    let tally = Tally::new();
    let told: Vec<u64> = (0..1_000).filter_map(|_| tally.count()).collect();
    assert_eq!(told, [1, 2, 3, 10, 100, 1_000]);
}

#[test]
fn each_call_is_counted_on_its_own() {
    let tallies = Tallies::new();
    for call in Call::ALL {
        assert_eq!(tallies.of(call).count(), Some(1), "{call:?}");
    }
    assert_eq!(tallies.of(Call::Build).count(), Some(2));
}
