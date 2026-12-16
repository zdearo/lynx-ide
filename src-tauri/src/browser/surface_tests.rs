use super::*;
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn pixel(b: u8) -> Frame {
    Frame {
        width: 1,
        height: 1,
        pixels: vec![b, 2, 3, 255],
    }
}

#[test]
fn page_frames_are_independent_and_resume_without_replaying_an_old_sequence() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let page = u32::MAX - 100;
    let other = page - 1;
    set_view(page, 1, 1, true, 10);
    set_view(other, 1, 1, true, 60);
    publish(page, pixel(1));
    publish(page, pixel(4));
    assert!(frame_bytes(other, 0).is_empty());
    let frame = frame_bytes(page, 0);
    assert_eq!(frame, [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 3, 2, 4, 255]);
    assert!(frame_bytes(page, 1).is_empty());
    set_view(page, 1, 1, false, 1);
    publish(page, pixel(8));
    assert!(frame_bytes(page, 0).is_empty());
    set_view(page, 1, 1, true, 10);
    publish(page, pixel(9));
    let resumed = frame_bytes(page, 1);
    assert_eq!(resumed[0], 2);
    assert_eq!(resumed[14], 9);
    forget(page);
    forget(other);
}

#[test]
fn an_invisible_view_must_not_evict_a_visible_page() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let first = u32::MAX - 200;
    for i in 0..MAX_SURFACES as u32 {
        set_view(first + i, 1, 1, true, 10);
    }
    set_view(first - 1, 1, 1, false, 1);
    let retained = (0..MAX_SURFACES as u32)
        .filter(|i| wants_frame(first + i))
        .count();
    for i in 0..MAX_SURFACES as u32 {
        forget(first + i);
    }
    forget(first - 1);
    assert_eq!(retained, MAX_SURFACES);
}

#[test]
fn budget_includes_current_pages_in_flight_conversion() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let page = u32::MAX - 300;
    set_view(page, 1, 1, true, 60);
    // Simulate the occupied budget without allocating large images.
    let other = page - 1;
    set_view(other, 1, 1, true, 60);
    {
        let mut map = lock_store();
        map.get_mut(&page).unwrap().reserved_bytes = 4;
        map.get_mut(&other).unwrap().reserved_bytes = MAX_FRAME_MEMORY_BYTES - 4;
    }
    publish(page, pixel(1));
    let total = lock_store()
        .values()
        .map(PageSurface::memory_bytes)
        .sum::<usize>();
    forget(page);
    forget(other);
    assert!(total <= MAX_FRAME_MEMORY_BYTES, "used {total}");
}

#[test]
fn scale_only_resize_discards_previous_pixels_and_keeps_logical_dimensions() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let page = u32::MAX - 500;
    set_view(page, 1, 1, true, 60);
    publish(page, pixel(1));
    assert!(!frame_bytes(page, 0).is_empty());
    let updated = set_view_with_scale(page, 1, 1, true, 60, 2.0);
    assert!(updated.resized);
    assert_eq!((updated.width, updated.height, updated.scale), (1, 1, 2.0));
    assert!(frame_bytes(page, 0).is_empty());
    assert!(!set_view_with_scale(page, 1, 1, true, 60, 2.0).resized);
    forget(page);
}

#[test]
fn physical_dimensions_fit_even_after_rounding_up() {
    for (w, h) in [(1920, 1080), (1440, 1920), (4096, 2560)] {
        let scale = f64::from(clamp_surface_scale(w, h, 4.0));
        assert!((f64::from(w) * scale).ceil() <= f64::from(MAX_WIDTH));
        assert!((f64::from(h) * scale).ceil() <= f64::from(MAX_HEIGHT));
        assert_eq!(clamp_surface_scale(w, h, f32::NAN), 1.0);
    }
}
