use rune::tok::{motion, type_};
use rune::{
    Align, Color, Cx, DisplayTarget, El, Live, OverlayLevel, OverlayOptions, OverlaySpec,
    ScreenEdge, col, el, row, text,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HudPhase {
    Hidden,
    Listening,
    Finishing { status: String },
    Toast {
        message: String,
        is_clipboard: bool,
        is_error: bool,
    },
}

pub struct HudState {
    pub phase: HudPhase,
    pub partial: String,
    pub bars: [Live<f32>; 5],
}

impl Default for HudState {
    fn default() -> Self {
        Self::new()
    }
}

impl HudState {
    pub fn new() -> Self {
        Self {
            phase: HudPhase::Hidden,
            partial: String::new(),
            bars: std::array::from_fn(|_| Live::new(0.28)),
        }
    }

    pub fn clone_bars(&self) -> [Live<f32>; 5] {
        std::array::from_fn(|i| self.bars[i].clone())
    }
}

/// Updates the 5 waveform bars smoothly from a normalized microphone RMS level (`0.0..=1.0`).
/// Drives Rune's `Live<f32>` directly with zero view rebuilds.
pub fn update_waveform_bars(bars: &[Live<f32>; 5], level: f32, tick: u32) {
    const WEIGHTS: [f32; 5] = [0.58, 0.86, 1.0, 0.82, 0.54];
    const PHASES: [f32; 5] = [0.0, 1.1, 2.3, 3.6, 4.9];
    let t = tick as f32 * 0.35;
    for i in 0..5 {
        let wave = 0.82 + 0.18 * (t + PHASES[i]).sin();
        let target = (0.24 + level * WEIGHTS[i] * wave * 0.92).clamp(0.22, 1.15);
        bars[i].set(target);
    }
}

pub fn hud_overlay_spec() -> OverlaySpec<HudState> {
    OverlaySpec::new("dictate-hud", (388.0, 68.0), hud_view)
        .edge(ScreenEdge::Bottom)
        .margin(26.0)
        .align(Align::Center)
        .interactive(false)
        .options(OverlayOptions {
            display: DisplayTarget::UnderPointer,
            level: OverlayLevel::AboveOverlays,
            prewarm: true,
            ..OverlayOptions::default()
        })
        .scenes(&[
            ("listening", |s: &mut HudState| {
                s.phase = HudPhase::Listening;
                s.partial = "Hello from Telegram TinyASR running locally on Windows".into();
                for (i, v) in [0.45, 0.85, 1.0, 0.72, 0.42].into_iter().enumerate() {
                    s.bars[i].set(v);
                }
            }),
            ("toast-clipboard", |s: &mut HudState| {
                s.phase = HudPhase::Toast {
                    message: "Copied to clipboard".into(),
                    is_clipboard: true,
                    is_error: false,
                };
            }),
        ])
}

fn hud_view(s: &HudState, _: &mut Cx<HudState>) -> El {
    let pill_bg = Color::srgb(0x181816).alpha(0.96);
    let pill_border = Color::srgb(0x2F2F2B).alpha(0.95);
    let text_primary = Color::srgb(0xC9C7C1);
    let text_muted = Color::srgb(0x83817B);
    let accent = Color::srgb(0xC9785A);
    let emerald = Color::srgb(0x52B788);
    let amber = Color::srgb(0xD4A359);
    let red = Color::srgb(0xD96B6B);

    let inner = match &s.phase {
        HudPhase::Hidden => {
            return el().w_full().h_full();
        }
        HudPhase::Listening => {
            let dot = el()
                .key("hud-dot")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(accent);

            let mut wave = row().key("hud-wave").items_center().gap(3.0).h(22.0);
            for (i, bar) in s.bars.iter().enumerate() {
                wave = wave.child(
                    el().key(format!("bar-{i}"))
                        .size(2.6, 19.0)
                        .radius(1.3)
                        .fill(accent)
                        .live_scale(bar),
                );
            }

            let caption = if s.partial.is_empty() {
                text("Listening…")
                    .font(type_::BODY)
                    .color(text_muted)
                    .truncate_head()
            } else {
                text(&s.partial)
                    .font(type_::BODY)
                    .color(text_primary)
                    .truncate_head()
            };

            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(dot)
                .child(wave)
                .child(el().grow(1.0).shrink().child(caption))
        }
        HudPhase::Finishing { status } => {
            let dot = el()
                .key("hud-dot")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(amber);
            let label = text(status)
                .font(type_::BODY)
                .color(text_primary)
                .truncate();
            row()
                .w_full()
                .items_center()
                .justify_center()
                .gap(10.0)
                .child(dot)
                .child(label)
        }
        HudPhase::Toast {
            message,
            is_clipboard,
            is_error,
        } => {
            let dot_color = if *is_error {
                red
            } else if *is_clipboard {
                amber
            } else {
                emerald
            };
            let dot = el()
                .key("hud-dot")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(dot_color);
            let label = text(message)
                .font(type_::BODY)
                .color(text_primary)
                .truncate();
            row()
                .w_full()
                .items_center()
                .justify_center()
                .gap(10.0)
                .child(dot)
                .child(label)
        }
    };

    col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .padding(8.0)
        .child(
            el().key("hud-pill")
                .w_full()
                .h(46.0)
                .px(18.0)
                .radius(23.0)
                .fill(pill_bg)
                .border(1.0, pill_border)
                .shadow(6.0, 20.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.42 })
                .items_center()
                .motion(motion::SNAPPY)
                .child(inner),
        )
}
