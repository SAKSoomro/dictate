use crate::app_state::{AppState, ModelStatus};
use crate::config::{AUTO_LANGUAGE, trigger_presets};
use crate::models::{LANGUAGES, language_display_name, pack_is_local};
use rune::tok::motion;
use rune::{Color, Cursor, Cx, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, text, text_input};

const TITLE_STYLE: TextStyle = TextStyle::new(18.0, 580.0).tracking(-0.25);
const SUBTITLE_STYLE: TextStyle = TextStyle::new(12.0, 420.0);
const SECTION_STYLE: TextStyle = TextStyle::new(12.5, 560.0);
const BODY_STYLE: TextStyle = TextStyle::new(13.0, 430.0).lh(18.0);
const SMALL_STYLE: TextStyle = TextStyle::new(11.5, 440.0).lh(16.0);
const KEYCAP_STYLE: TextStyle = TextStyle::new(12.0, 560.0).mono();
const CHIP_STYLE: TextStyle = TextStyle::new(11.5, 500.0);
const BTN_STYLE: TextStyle = TextStyle::new(12.0, 540.0);

static MIC_ICON: Icon = Icon {
    name: "dictate-mic",
    view: 24.0,
    body: r#"<path d="M12 2.5a3.5 3.5 0 0 0-3.5 3.5v6a3.5 3.5 0 0 0 7 0V6A3.5 3.5 0 0 0 12 2.5Z" fill="currentColor"/><path d="M5.75 11.5a.75.75 0 0 0-1.5 0 7.75 7.75 0 0 0 7 7.71V21.5H8.5a.75.75 0 0 0 0 1.5h7a.75.75 0 0 0 0-1.5h-2.75v-2.29a7.75 7.75 0 0 0 7-7.71.75.75 0 0 0-1.5 0 6.25 6.25 0 1 1-12.5 0Z" fill="currentColor"/>"#,
};

static CHEVRON_DOWN: Icon = Icon {
    name: "chevron-down",
    view: 16.0,
    body: r#"<path d="M4 6.25 8 10.25 12 6.25" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static CHEVRON_UP: Icon = Icon {
    name: "chevron-up",
    view: 16.0,
    body: r#"<path d="M4 9.75 8 5.75 12 9.75" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Refined charcoal dark palette with varied tonal surfaces and calm, low-contrast off-white text.
struct Palette {
    canvas: Color,
    card_primary: Color,
    card_secondary: Color,
    well: Color,
    border: Color,
    border_subtle: Color,
    text: Color,
    text_muted: Color,
    text_subtle: Color,
    accent: Color,
    accent_soft: Color,
    accent_hover: Color,
    keycap_bg: Color,
    keycap_border: Color,
    chip_bg: Color,
    chip_hover: Color,
    danger: Color,
    danger_soft: Color,
}

impl Palette {
    fn charcoal() -> Self {
        Self {
            canvas: Color::srgb(0x131312),
            card_primary: Color::srgb(0x1B1B19),
            card_secondary: Color::srgb(0x181816),
            well: Color::srgb(0x141412),
            border: Color::srgb(0x2B2B27),
            border_subtle: Color::srgb(0x232320),
            // Low-contrast soft off-white text (easy on the eyes, zero harsh #FFFFFF glare)
            text: Color::srgb(0xC8C6C0),
            text_muted: Color::srgb(0x84827C),
            text_subtle: Color::srgb(0x605E59),
            accent: Color::srgb(0xC9785A),
            accent_soft: Color {
                r: 0.788,
                g: 0.471,
                b: 0.353,
                a: 0.14,
            },
            accent_hover: Color::srgb(0xD48466),
            keycap_bg: Color::srgb(0x232320),
            keycap_border: Color::srgb(0x363631),
            chip_bg: Color::srgb(0x22221F),
            chip_hover: Color::srgb(0x2B2B27),
            danger: Color::srgb(0xD97070),
            danger_soft: Color {
                r: 0.851,
                g: 0.439,
                b: 0.439,
                a: 0.13,
            },
        }
    }
}

pub fn view(s: &AppState, _cx: &mut Cx<AppState>) -> El {
    let p = Palette::charcoal();

    col()
        .w_full()
        .h_full()
        .fill(p.canvas)
        .padding(20.0)
        .gap(14.0)
        .child(header_section(&p))
        .child(shortcut_card(s, &p))
        .child(language_card(s, &p))
        .child(el().grow(1.0))
        .child(footer_row(&p))
}

fn header_section(p: &Palette) -> El {
    let badge = el()
        .size(34.0, 34.0)
        .radius(9.0)
        .fill(p.card_primary)
        .border(1.0, p.border)
        .center()
        .child(icon(&MIC_ICON, 17.0).color(p.accent));

    let title_block = col()
        .gap(1.0)
        .child(text("Dictate").font(TITLE_STYLE).color(p.text))
        .child(
            text("Local speech to text · TinyASR")
                .font(SUBTITLE_STYLE)
                .color(p.text_subtle),
        );

    row()
        .w_full()
        .items_center()
        .gap(11.0)
        .child(badge)
        .child(title_block)
}

fn shortcut_card(s: &AppState, p: &Palette) -> El {
    let recording = s.recording_shortcut;

    let heading = col()
        .gap(2.0)
        .child(text("Shortcut").font(SECTION_STYLE).color(p.text))
        .child(
            text("Hold this key anywhere to dictate.")
                .font(SMALL_STYLE)
                .color(p.text_muted),
        );

    let key_display = if recording {
        row()
            .items_center()
            .gap(8.0)
            .child(el().size(7.0, 7.0).radius(3.5).fill(p.accent))
            .child(
                text("Press any shortcut…  (Esc to cancel)")
                    .font(BODY_STYLE)
                    .color(p.accent),
            )
    } else {
        let caps = s.config.trigger.keycaps();
        let mut r = row().items_center().gap(6.0);
        for (i, cap) in caps.iter().enumerate() {
            if i > 0 && cap != "2×" && caps[i - 1] != "2×" {
                r = r.child(text("+").font(SMALL_STYLE).color(p.text_subtle));
            }
            r = r.child(
                el().px(9.0)
                    .py(5.0)
                    .radius(7.0)
                    .fill(p.keycap_bg)
                    .border(1.0, p.keycap_border)
                    .child(text(cap).font(KEYCAP_STYLE).color(p.text)),
            );
        }
        r
    };

    let action_btn = el()
        .key("change-shortcut-btn")
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .px(12.0)
        .py(6.0)
        .radius(8.0)
        .fill(if recording { p.chip_bg } else { p.accent })
        .hover_fill(if recording {
            p.chip_hover
        } else {
            p.accent_hover
        })
        .motion(motion::SNAPPY)
        .on_press(|s: &mut AppState| {
            s.recording_shortcut = !s.recording_shortcut;
            if s.recording_shortcut {
                s.shortcut_error = None;
                s.lang_picker_open = false;
            }
        })
        .child(
            text(if recording { "Cancel" } else { "Change" })
                .font(BTN_STYLE)
                .color(if recording {
                    p.text
                } else {
                    Color::srgb(0x161412)
                }),
        );

    let shortcut_well = row()
        .key("shortcut-well")
        .w_full()
        .items_center()
        .justify_between()
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(if recording { p.accent_soft } else { p.well })
        .border(1.0, if recording { p.accent } else { p.border_subtle })
        .motion(motion::SNAPPY)
        .child(key_display)
        .child(action_btn);

    let mut presets_row = row().w_full().flex_wrap().gap(6.0);
    for (idx, preset) in trigger_presets().into_iter().enumerate() {
        let active = !recording && s.config.trigger == preset.trigger;
        let trigger_clone = preset.trigger.clone();
        presets_row = presets_row.child(
            el().key(format!("preset-{idx}"))
                .role("button")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .px(9.0)
                .py(5.0)
                .radius(7.0)
                .fill(if active { p.accent_soft } else { p.chip_bg })
                .hover_fill(if active { p.accent_soft } else { p.chip_hover })
                .border(
                    1.0,
                    if active {
                        p.accent.alpha(0.45)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .on_press(move |s: &mut AppState| {
                    s.apply_trigger(trigger_clone.clone());
                })
                .child(
                    text(preset.label)
                        .font(CHIP_STYLE)
                        .color(if active { p.accent } else { p.text_muted }),
                ),
        );
    }

    let mut card = col()
        .key("shortcut-card")
        .w_full()
        .padding(16.0)
        .gap(11.0)
        .radius(14.0)
        .fill(p.card_primary)
        .border(1.0, p.border)
        .child(heading)
        .child(shortcut_well)
        .child(presets_row);

    if let Some(err) = &s.shortcut_error {
        card = card.child(
            el().w_full()
                .px(10.0)
                .py(7.0)
                .radius(8.0)
                .fill(p.danger_soft)
                .child(text(err).w_full().shrink().font(SMALL_STYLE).color(p.danger).wrap()),
        );
    }

    card
}

fn language_card(s: &AppState, p: &Palette) -> El {
    let selected_name = language_display_name(&s.config.language);
    let is_auto = s.config.language.eq_ignore_ascii_case(AUTO_LANGUAGE);
    let sub_label = if is_auto {
        "Auto-detects across 75 languages"
    } else {
        "75 languages · Auto-detect available"
    };

    let trigger_row = row()
        .key("lang-selector-btn")
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .items_center()
        .justify_between()
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(p.well)
        .hover_fill(p.chip_bg)
        .border(
            1.0,
            if s.lang_picker_open {
                p.accent.alpha(0.6)
            } else {
                p.border_subtle
            },
        )
        .motion(motion::SNAPPY)
        .on_press(|s: &mut AppState| {
            s.lang_picker_open = !s.lang_picker_open;
            if s.lang_picker_open {
                s.recording_shortcut = false;
            }
        })
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(text(selected_name).font(BODY_STYLE).color(p.text))
                .child(
                    text(if is_auto {
                        "TinyLID"
                    } else {
                        &s.config.language
                    })
                    .font(SMALL_STYLE)
                    .color(p.text_subtle),
                ),
        )
        .child(
            icon(
                if s.lang_picker_open {
                    &CHEVRON_UP
                } else {
                    &CHEVRON_DOWN
                },
                14.0,
            )
            .color(p.text_muted),
        );

    let mut card = col()
        .key("language-card")
        .w_full()
        .padding(16.0)
        .gap(10.0)
        .radius(14.0)
        .fill(p.card_secondary)
        .border(1.0, p.border)
        .child(
            col()
                .gap(2.0)
                .child(text("Language").font(SECTION_STYLE).color(p.text))
                .child(text(sub_label).font(SMALL_STYLE).color(p.text_muted)),
        )
        .child(trigger_row);

    if s.lang_picker_open {
        card = card.child(language_picker_panel(s, p));
    }

    match &s.model_status {
        ModelStatus::Ready => {}
        ModelStatus::Busy { stage, fraction } => {
            let pct = fraction.unwrap_or(0.15).clamp(0.04, 1.0);
            let bar = el()
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(p.well)
                .child(el().h(4.0).w(380.0 * pct).max_w_full().radius(2.0).fill(p.accent));
            card = card.child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(text(stage).font(SMALL_STYLE).color(p.text_muted).truncate())
                            .child(
                                text(
                                    fraction
                                        .map(|f| format!("{:.0}%", f * 100.0))
                                        .unwrap_or_default(),
                                )
                                .font(SMALL_STYLE)
                                .color(p.text_subtle),
                            ),
                    )
                    .child(bar),
            );
        }
        ModelStatus::Error(err) => {
            card = card.child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(9.0)
                    .fill(p.danger_soft)
                    .child(
                        col().grow(1.0).shrink().min_w(0.0).child(
                            text(err)
                                .w_full()
                                .shrink()
                                .font(SMALL_STYLE)
                                .color(p.danger)
                                .wrap(),
                        ),
                    )
                    .child(
                        el().key("retry-model-btn")
                            .role("button")
                            .focusable(true)
                            .cursor(Cursor::Pointer)
                            .px(11.0)
                            .py(5.0)
                            .radius(7.0)
                            .fill(p.accent)
                            .hover_fill(p.accent_hover)
                            .on_press(|s: &mut AppState| s.retry_language_pack())
                            .child(text("Retry").font(CHIP_STYLE).color(Color::srgb(0x161412))),
                    ),
            );
        }
    }

    card
}

fn language_picker_panel(s: &AppState, p: &Palette) -> El {
    let query = s.lang_search.text.trim().to_ascii_lowercase();

    let search_box = el()
        .key("lang-search-box")
        .w_full()
        .px(10.0)
        .py(7.0)
        .radius(8.0)
        .fill(p.well)
        .border(1.0, p.border_subtle)
        .child(
            text_input(&s.lang_search, BODY_STYLE)
                .key("lang-search-input")
                .w_full()
                .single_line()
                .color(p.text)
                .placeholder("Search 75 languages…", p.text_subtle)
                .on_edit(|s: &mut AppState| &mut s.lang_search),
        );

    let mut list = col()
        .key("lang-scroll-list")
        .w_full()
        .h(148.0)
        .min_h(0.0)
        .gap(2.0)
        .scroll(ScrollSpec::default());

    let show_auto = query.is_empty() || "auto-detect".contains(&query) || "auto".contains(&query);
    if show_auto {
        let selected = s.config.language.eq_ignore_ascii_case(AUTO_LANGUAGE);
        list = list.child(language_option_row(
            "lang-opt-auto",
            "Auto-detect",
            "All 75 · Built-in",
            selected,
            AUTO_LANGUAGE,
            p,
        ));
    }

    let mut count = usize::from(show_auto);
    for entry in LANGUAGES {
        if !query.is_empty()
            && !entry.name.to_ascii_lowercase().contains(&query)
            && !entry.code.to_ascii_lowercase().contains(&query)
        {
            continue;
        }
        count += 1;
        let selected = s.config.language.eq_ignore_ascii_case(entry.code);
        let tag = if entry.bundled {
            "Built-in"
        } else if pack_is_local(entry.pack) {
            "Offline"
        } else {
            entry.code
        };
        list = list.child(language_option_row(
            &format!("lang-opt-{}", entry.code),
            entry.name,
            tag,
            selected,
            entry.code,
            p,
        ));
    }

    if count == 0 {
        list = list.child(
            el().w_full()
                .py(18.0)
                .center()
                .child(text("No matching languages").font(SMALL_STYLE).color(p.text_subtle)),
        );
    }

    col()
        .key("lang-picker-panel")
        .w_full()
        .gap(8.0)
        .padding(8.0)
        .radius(10.0)
        .fill(p.canvas)
        .border(1.0, p.border_subtle)
        .child(search_box)
        .child(list)
}

fn language_option_row(
    key: &str,
    name: &str,
    tag: &str,
    selected: bool,
    code: &'static str,
    p: &Palette,
) -> El {
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .items_center()
        .justify_between()
        .px(10.0)
        .py(7.0)
        .radius(7.0)
        .fill(if selected {
            p.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if selected { p.accent_soft } else { p.chip_bg })
        .on_press(move |s: &mut AppState| s.select_language(code))
        .child(
            text(name)
                .font(BODY_STYLE)
                .color(if selected { p.accent } else { p.text }),
        )
        .child(
            text(tag)
                .font(SMALL_STYLE)
                .color(if selected { p.accent } else { p.text_subtle }),
        )
}

fn footer_row(p: &Palette) -> El {
    row()
        .w_full()
        .items_center()
        .justify_between()
        .px(2.0)
        .child(
            text("Stays active in the system tray when closed.")
                .font(SMALL_STYLE)
                .color(p.text_subtle),
        )
        .child(
            el().key("quit-btn")
                .role("button")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .px(8.0)
                .py(4.0)
                .radius(6.0)
                .hover_fill(p.chip_bg)
                .on_press(|_: &mut AppState, tx: &mut Tx| tx.quit())
                .child(text("Quit").font(CHIP_STYLE).color(p.text_muted)),
        )
}
