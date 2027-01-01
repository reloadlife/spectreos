use super::*;

const MS: Duration = Duration::from_millis(1);

/// Draw whenever allowed for one second, asking for the next frame right after each one.
fn frames_in_a_second(pacer: &mut Pacer, draw: Duration) -> u32 {
    let start = Instant::now();
    let mut now = start;
    let mut frames = 0;
    while now < start + Duration::from_secs(1) {
        pacer.frame_started(now);
        frames += 1;
        now += draw;
        if !pacer.may_draw(now) {
            now = pacer.due().unwrap();
        }
    }
    frames
}

#[test]
fn a_timer_holds_an_endless_animation_to_about_the_display_rate() {
    let mut pacer = Pacer::new(Pace::Timer);
    let frames = frames_in_a_second(&mut pacer, MS / 10);
    assert!((60..=68).contains(&frames), "{frames}");
    pacer.set_refresh_rate(Some(144_000));
    let frames = frames_in_a_second(&mut pacer, MS / 10);
    assert!((144..=162).contains(&frames), "{frames}");
}

#[test]
fn frames_slower_than_the_display_are_not_delayed() {
    let mut pacer = Pacer::new(Pace::Timer);
    let start = Instant::now();
    pacer.frame_started(start);
    assert!(pacer.may_draw(start + 17 * MS));
    assert_eq!(pacer.due(), None);
}

#[test]
fn a_frame_drawn_early_also_serves_the_one_that_was_due() {
    let mut pacer = Pacer::new(Pace::Timer);
    let start = Instant::now();
    pacer.frame_started(start);
    assert!(!pacer.may_draw(start + MS));
    assert!(pacer.due().is_some());
    pacer.frame_started(start + 2 * MS);
    assert_eq!(pacer.due(), None);
}

#[test]
fn hiding_the_window_drops_the_due_frame() {
    let mut pacer = Pacer::new(Pace::Timer);
    let start = Instant::now();
    pacer.frame_started(start);
    assert!(!pacer.may_draw(start + MS));
    pacer.cancel();
    assert_eq!(pacer.due(), None);
}

#[test]
fn the_compositor_is_left_to_pace_its_own_frames() {
    let mut pacer = Pacer::new(Pace::Compositor);
    let start = Instant::now();
    for i in 0..100 {
        pacer.frame_started(start + MS * i);
        assert!(pacer.may_draw(start + MS * i));
    }
}

#[test]
fn swaps_that_do_not_wait_are_noticed() {
    let mut pacer = Pacer::new(Pace::Swap);
    let frames = frames_in_a_second(&mut pacer, MS / 10);
    assert!(frames <= 68 + u32::from(QUICK_FRAMES), "{frames}");
    assert_eq!(pacer.pace, Pace::Timer);
}

#[test]
fn swaps_that_wait_stay_trusted_after_a_few_queued_frames() {
    let mut pacer = Pacer::new(Pace::Swap);
    let start = Instant::now();
    for i in 0..3 {
        pacer.frame_started(start + MS * i);
    }
    for i in 1..100 {
        pacer.frame_started(start + 16 * MS * i);
        assert!(pacer.may_draw(start + 16 * MS * i));
    }
    assert_eq!(pacer.pace, Pace::Swap);
}

#[test]
fn unknown_or_odd_display_rates_fall_back_to_sane_ones() {
    assert_eq!(interval(None), interval(Some(60_000)));
    assert_eq!(interval(Some(0)), interval(Some(60_000)));
    assert_eq!(interval(Some(1)), interval(Some(24_000)));
    assert_eq!(interval(Some(u32::MAX)), Duration::from_millis(2));
}
