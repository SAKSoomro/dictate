use rune::TrayIcon;

/// Renders a crisp 32×32 RGBA microphone icon for the Windows notification tray.
/// When `listening` is true, renders in Claude terracotta (`#D97757`) with a live ring;
/// otherwise renders a clean monochrome template icon that Windows auto-tints for light/dark taskbars.
pub fn build_tray_icon(listening: bool) -> TrayIcon {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];

    let (r, g, b) = if listening {
        (0xD9u8, 0x77u8, 0x57u8)
    } else {
        (0xFFu8, 0xFFu8, 0xFFu8)
    };

    let set_px = |buf: &mut [u8], x: i32, y: i32, alpha: f32| {
        if x < 0 || y < 0 || x >= SIZE as i32 || y >= SIZE as i32 {
            return;
        }
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 {
            return;
        }
        let idx = ((y as u32 * SIZE + x as u32) * 4) as usize;
        if a > buf[idx + 3] {
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = a;
        }
    };

    for y in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            // Microphone capsule: centered at x=16, y from 6..18, half-width=4.2
            let cap_dx = fx - 16.0;
            let cap_cy = fy.clamp(9.5, 16.5);
            let cap_dist = ((cap_dx * cap_dx) + (fy - cap_cy).powi(2)).sqrt() - 4.2;
            let cap_alpha = (0.75 - cap_dist).clamp(0.0, 1.0);

            // U-shaped stand arc: center (16, 16.5), radius 7.8, bottom half (y >= 15.5)
            let mut arc_alpha = 0.0f32;
            if fy >= 15.0 {
                let d = ((fx - 16.0).powi(2) + (fy - 16.5).powi(2)).sqrt();
                let ring = (d - 7.6).abs() - 1.25;
                arc_alpha = (0.75 - ring).clamp(0.0, 1.0);
            }

            // Stem: x=16, y from 24..28.5
            let mut stem_alpha = 0.0f32;
            if (23.5..=28.5).contains(&fy) {
                let d = (fx - 16.0).abs() - 1.25;
                stem_alpha = (0.75 - d).clamp(0.0, 1.0);
            }

            // Base foot: y=28.5, x from 11.5..20.5
            let mut base_alpha = 0.0f32;
            if (11.0..=21.0).contains(&fx) {
                let d = (fy - 28.5).abs() - 1.25;
                base_alpha = (0.75 - d).clamp(0.0, 1.0);
            }

            // Subtle outer pulse ring when actively listening
            let mut ring_alpha = 0.0f32;
            if listening {
                let d = ((fx - 16.0).powi(2) + (fy - 16.0).powi(2)).sqrt();
                let ring = (d - 14.2).abs() - 0.95;
                ring_alpha = (0.75 - ring).clamp(0.0, 1.0) * 0.55;
            }

            let alpha = cap_alpha
                .max(arc_alpha)
                .max(stem_alpha)
                .max(base_alpha)
                .max(ring_alpha);
            set_px(&mut rgba, x, y, alpha);
        }
    }

    let icon = TrayIcon::rgba(SIZE, SIZE, rgba);
    if listening { icon } else { icon.template(true) }
}
