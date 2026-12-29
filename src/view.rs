//! UI приложения (Rune): мобильный макет «Диктофон v6» — вкладки «Общее» и «Записи»,
//! визуализация записи (сфера/волна/нет), всплывающая живая расшифровка, плеер с волной
//! и настройками (темы, визуализация, язык, распознавание, проект).

use std::path::PathBuf;

use rune::tok::type_;
use rune::{
    Color, Cursor, Cx, Drag, El, LineCap, Phase, ScrollSpec, Shape, TextEdit, TextStyle, Tx, canvas,
    canvas_with, col, el, row, spacer, text, text_input,
};

use crate::app::State;
use crate::asr::LANGS;
use crate::audio;
use crate::store::{self, Item};
use crate::vis::VisMode;

// ---------------------------------------------------------------------------
// Палитры тем (строгие: один акцентный тон + нейтрали)
// ---------------------------------------------------------------------------

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

/// Цвета текущей темы.
#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: Color,
    pub surface: Color,
    pub surface2: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent2: Color,
    pub danger: Color,
    pub ok: Color,
}

fn mixc(a: Color, b: Color, k: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: 1.0,
    }
}

fn from_hex(hex: u32) -> Color {
    rgb(
        ((hex >> 16) & 255) as u8,
        ((hex >> 8) & 255) as u8,
        (hex & 255) as u8,
    )
}

/// Палитра по идентификатору темы (встроенные) — плюс «своя» из RGB-пары.
pub fn palette(theme: &str) -> Pal {
    match theme {
        "light" => Pal {
            bg: rgb(244, 245, 248),
            surface: rgb(255, 255, 255),
            surface2: rgb(236, 238, 243),
            border: rgba(15, 20, 40, 0.10),
            text: rgb(20, 24, 34),
            muted: rgb(102, 110, 126),
            accent: rgb(47, 111, 228),
            accent2: rgb(90, 140, 240),
            danger: rgb(217, 59, 65),
            ok: rgb(46, 158, 122),
        },
        "graphite" => Pal {
            bg: rgb(14, 15, 17),
            surface: rgb(23, 24, 27),
            surface2: rgb(33, 35, 39),
            border: rgba(255, 255, 255, 0.09),
            text: rgb(236, 238, 242),
            muted: rgb(144, 150, 161),
            accent: rgb(154, 167, 184),
            accent2: rgb(185, 196, 211),
            danger: rgb(229, 72, 77),
            ok: rgb(111, 181, 154),
        },
        "mint" => Pal {
            bg: rgb(7, 17, 14),
            surface: rgb(13, 26, 21),
            surface2: rgb(19, 38, 30),
            border: rgba(255, 255, 255, 0.08),
            text: rgb(232, 243, 238),
            muted: rgb(127, 154, 144),
            accent: rgb(63, 174, 143),
            accent2: rgb(92, 195, 166),
            danger: rgb(229, 72, 77),
            ok: rgb(122, 201, 168),
        },
        "ocean" => Pal {
            bg: rgb(5, 11, 22),
            surface: rgb(11, 21, 38),
            surface2: rgb(16, 30, 54),
            border: rgba(255, 255, 255, 0.08),
            text: rgb(233, 241, 252),
            muted: rgb(126, 148, 176),
            accent: rgb(56, 152, 255),
            accent2: rgb(94, 186, 255),
            danger: rgb(229, 72, 77),
            ok: rgb(88, 184, 174),
        },
        "sunset" => Pal {
            bg: rgb(22, 11, 9),
            surface: rgb(35, 19, 16),
            surface2: rgb(48, 26, 21),
            border: rgba(255, 255, 255, 0.08),
            text: rgb(250, 238, 232),
            muted: rgb(176, 142, 130),
            accent: rgb(255, 138, 76),
            accent2: rgb(255, 174, 106),
            danger: rgb(229, 72, 77),
            ok: rgb(122, 201, 158),
        },
        "violet" => Pal {
            bg: rgb(13, 9, 22),
            surface: rgb(22, 16, 36),
            surface2: rgb(31, 23, 50),
            border: rgba(255, 255, 255, 0.08),
            text: rgb(240, 235, 252),
            muted: rgb(154, 140, 182),
            accent: rgb(167, 120, 255),
            accent2: rgb(196, 154, 255),
            danger: rgb(229, 72, 77),
            ok: rgb(122, 201, 182),
        },
        "paper" => Pal {
            bg: rgb(246, 242, 236),
            surface: rgb(255, 253, 249),
            surface2: rgb(238, 233, 224),
            border: rgba(40, 30, 20, 0.12),
            text: rgb(34, 28, 22),
            muted: rgb(120, 108, 96),
            accent: rgb(196, 98, 45),
            accent2: rgb(224, 130, 74),
            danger: rgb(200, 52, 58),
            ok: rgb(52, 140, 102),
        },
        "custom" => Pal::default(),
        _ => Pal {
            bg: rgb(7, 8, 11),
            surface: rgb(19, 22, 29),
            surface2: rgb(27, 31, 41),
            border: rgba(255, 255, 255, 0.08),
            text: rgb(238, 241, 246),
            muted: rgb(138, 145, 160),
            accent: rgb(79, 142, 247),
            accent2: rgb(111, 168, 255),
            danger: rgb(229, 72, 77),
            ok: rgb(88, 184, 154),
        },
    }
}

/// Тема «своя»: строится из фона и акцента (0xRRGGBB); остальное выводится автоматически.
pub fn palette_custom(bg_hex: u32, accent_hex: u32) -> Pal {
    let bg = from_hex(bg_hex);
    let accent = from_hex(accent_hex);
    let lum = bg.r * 0.2126 + bg.g * 0.7152 + bg.b * 0.0722;
    let dark = lum < 0.5;
    let white = Color::WHITE;
    let black = Color::BLACK;
    let surface = if dark { mixc(bg, white, 0.065) } else { mixc(bg, white, 0.55) };
    let surface2 = if dark { mixc(bg, white, 0.12) } else { mixc(bg, black, 0.07) };
    let text = if dark { mixc(bg, white, 0.92) } else { mixc(bg, black, 0.88) };
    let muted = if dark { mixc(bg, white, 0.56) } else { mixc(bg, black, 0.48) };
    let accent2 = if dark { mixc(accent, white, 0.22) } else { mixc(accent, white, 0.18) };
    Pal {
        bg,
        surface,
        surface2,
        border: if dark { white.alpha(0.09) } else { black.alpha(0.12) },
        text,
        muted,
        accent,
        accent2,
        danger: rgb(229, 72, 77),
        ok: rgb(88, 184, 154),
    }
}

/// Палитра с учётом настроек «своей» темы.
pub fn palette_for(theme: &str, custom_bg: u32, custom_accent: u32) -> Pal {
    if theme == "custom" {
        palette_custom(custom_bg, custom_accent)
    } else {
        palette(theme)
    }
}

impl Default for Pal {
    fn default() -> Self {
        palette("neon")
    }
}

// ---------------------------------------------------------------------------
// Типографика и иконки
// ---------------------------------------------------------------------------

const T_H1: TextStyle = TextStyle::new(19.0, 700.0);
const T_H2: TextStyle = TextStyle::new(15.0, 600.0);
const T_BODY: TextStyle = TextStyle::new(14.0, 400.0);
const T_LABEL: TextStyle = TextStyle::new(12.0, 500.0);
const T_CAP: TextStyle = TextStyle::new(10.5, 600.0);
const T_TIMER: TextStyle = TextStyle::new(38.0, 500.0).mono();
const T_MONO: TextStyle = TextStyle::new(13.0, 500.0).mono();

const IC_MIC: &str = "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3ZM5 11a7 7 0 0 0 14 0M12 18v3";
const IC_CLOCK: &str = "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18ZM12 7v5l3 2";
const IC_FOLDER: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
const IC_PLUS: &str = "M12 5v14M5 12h14";
const IC_PENCIL: &str = "M4 20l4.2-1L19 8.2 15.8 5 5 15.8zM13.6 7.2l3.2 3.2";
const IC_GEAR: &str = "M12 15a3 3 0 1 0 0-6a3 3 0 0 0 0 6ZM19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.9 2.9l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.9-2.9l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.9-2.9l.1.1a1.7 1.7 0 0 0 1.9.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.9 2.9l-.1.1a1.7 1.7 0 0 0-.3 1.9v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z";
const IC_CLOSE: &str = "M6 6l12 12M18 6L6 18";
const IC_SEARCH: &str = "M11 4a7 7 0 1 0 0 14a7 7 0 0 0 0-14ZM20 20l-3.5-3.5";
const IC_COPY: &str = "M8 8h11v12H8zM5 16V6a2 2 0 0 1 2-2h9";
const IC_TRASH: &str = "M4 7h16M9 7V5h6v2M6.5 7l1 13h9l1-13M10 11v6M14 11v6";
const IC_REFRESH: &str = "M20 11a8 8 0 1 0-2.3 6.3M20 4v7h-7";
const IC_IMPORT: &str = "M12 4v11M7.5 10.5L12 15l4.5-4.5M5 19h14";
const IC_SCAN: &str = "M4 7V5a1 1 0 0 1 1-1h2M17 4h2a1 1 0 0 1 1 1v2M20 17v2a1 1 0 0 1-1 1h-2M7 20H5a1 1 0 0 1-1-1v-2M4 12h16";
const IC_STAR: &str = "M12 2l2.2 7.8L22 12l-7.8 2.2L12 22l-2.2-7.8L2 12l7.8-2.2z";

fn icon_stroke(d: &str, color: Color, size: f32) -> El {
    canvas(
        Shape::new()
            .view_box(24.0, 24.0)
            .stroke_svg(d, 1.8, LineCap::Round, color),
    )
    .size(size, size)
}

fn icon_fill(d: &str, color: Color, size: f32) -> El {
    canvas(Shape::new().view_box(24.0, 24.0).fill_svg(d, color)).size(size, size)
}

const PLAY_D: &str = "M8 5.5v13l10-6.5z";
const PAUSE_D: &str = "M7 5.5h3.4v13H7zM13.6 5.5H17v13h-3.4z";
const STOP_D: &str = "M7 7h10v10H7z";

fn disc(color: Color, size: f32) -> El {
    let r = size / 2.0;
    canvas(Shape::new().rounded_rect([0.0, 0.0, size, size], r, color)).size(size, size)
}

// ---------------------------------------------------------------------------
// Форматирование
// ---------------------------------------------------------------------------

/// "1:23" или "1:02:03".
pub fn fmt_duration(secs: f32) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "0:12.3" для идущей записи.
pub fn fmt_elapsed(secs: f32) -> String {
    let tenths = (secs.max(0.0) * 10.0) as u64;
    let m = tenths / 600;
    let s = (tenths % 600) as f32 / 10.0;
    format!("{m}:{s:04.1}")
}

/// "28.12.2026 18:40" по локальному времени.
pub fn fmt_date(unix: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(unix, 0)
        .single()
        .map(|d| d.format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default()
}

/// Склонение слова «слово» по числу.
pub fn plural_words(n: usize) -> &'static str {
    let n100 = n % 100;
    let n10 = n % 10;
    if (11..=14).contains(&n100) {
        "слов"
    } else if n10 == 1 {
        "слово"
    } else if (2..=4).contains(&n10) {
        "слова"
    } else {
        "слов"
    }
}

fn snippet(text: &str, max_chars: usize) -> String {
    let clean: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    if clean.len() > max_chars {
        format!("{}…", clean[..max_chars].iter().collect::<String>())
    } else {
        clean.into_iter().collect()
    }
}

// ---------------------------------------------------------------------------
// Кнопки
// ---------------------------------------------------------------------------

fn icon_btn(key: impl Into<String>, d: &str, pal: Pal) -> El {
    el()
        .key(key.into())
        .role("button")
        .label("Кнопка")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(36.0, 36.0)
        .center()
        .radius(10.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .hover_fill(pal.surface2)
        .press_fill(pal.surface2)
        .child(icon_stroke(d, pal.muted, 18.0))
}

fn btn(key: impl Into<String>, label: &str, primary: bool, pal: Pal) -> El {
    let (fill, ink) = if primary {
        (pal.accent, Color::WHITE)
    } else {
        (pal.surface2, pal.text)
    };
    el()
        .key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(32.0)
        .px(12.0)
        .center()
        .radius(9.0)
        .fill(fill)
        .border(1.0, if primary { pal.accent } else { pal.border })
        .hover_fill(if primary { pal.accent.brightness(1.08) } else { pal.hover() })
        .press_fill(if primary { pal.accent.brightness(0.92) } else { pal.surface2 })
        .child(text(label).font(T_LABEL).color(ink))
}

fn chip(key: impl Into<String>, label: &str, active: bool, pal: Pal) -> El {
    let (fill, ink, border) = if active {
        (pal.accent, Color::WHITE, pal.accent)
    } else {
        (pal.surface, pal.muted, pal.border)
    };
    el()
        .key(key.into())
        .role("option")
        .label(label.to_string())
        .checked(active)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(11.0)
        .center()
        .radius(999.0)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(if active { pal.accent.brightness(1.06) } else { pal.surface2 })
        .press_fill(if active { pal.accent.brightness(0.94) } else { pal.surface2 })
        .child(text(label).font(T_LABEL).color(ink))
}

impl Pal {
    fn hover(self) -> Color {
        Color {
            r: self.surface2.r * 1.1,
            g: self.surface2.g * 1.1,
            b: self.surface2.b * 1.1,
            a: 1.0,
        }
    }
}

/// «Стекло»: размытие фона + полупрозрачная заливка (сила размытия из настроек).
fn frost(e: El, blur: f32, tint: Color) -> El {
    if blur > 0.5 {
        // сильно прозрачная заливка — блюр реально виден сквозь «стекло»
        e.backdrop_blur(blur).fill(tint.alpha(tint.a * 0.45))
    } else {
        e.fill(tint)
    }
}

/// Строка настройки: подпись · [−] значение [+] (шаговый регулятор).
fn stepper(
    key: &str,
    label: &str,
    value: String,
    pal: Pal,
    dec: impl Fn(&mut State) + 'static,
    inc: impl Fn(&mut State) + 'static,
) -> El {
    let btn = |k: String, glyph: &'static str, f: Box<dyn Fn(&mut State)>| -> El {
        el()
            .key(k)
            .role("button")
            .label(if glyph == "−" { "Уменьшить" } else { "Увеличить" })
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .size(28.0, 28.0)
            .center()
            .radius(8.0)
            .fill(pal.surface2)
            .border(1.0, pal.border)
            .hover_fill(pal.surface2.brightness(1.15))
            .child(text(glyph).font(T_LABEL).color(pal.text))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                f(s);
                s.persist_settings();
                tx.instant();
            })
    };
    row()
        .key(format!("{key}-row"))
        .w_full()
        .gap(8.0)
        .items_center()
        .child(text(label.to_string()).font(T_LABEL).color(pal.text).grow(1.0))
        .child(btn(format!("{key}-dec"), "−", Box::new(dec)))
        .child(
            el().w(48.0).center().child(text(value).font(T_MONO).color(pal.text)),
        )
        .child(btn(format!("{key}-inc"), "+", Box::new(inc)))
}

/// Строка настройки + пояснение, за что отвечает параметр.
fn stepper_hint(
    key: &str,
    label: &str,
    value: String,
    pal: Pal,
    dec: impl Fn(&mut State) + 'static,
    inc: impl Fn(&mut State) + 'static,
    hint: &'static str,
) -> El {
    col()
        .key(format!("{key}-cell"))
        .w_full()
        .gap(1.0)
        .child(stepper(key, label, value, pal, dec, inc))
        .child(
            el()
                .px(2.0)
                .w_full()
                .child(text(hint.to_string()).font(T_LABEL).color(pal.muted)),
        )
}

/// Пикер цвета из RGB: образец + три канала (R/G/B, шаг 16).
fn rgb_picker(
    key: &'static str,
    title: &str,
    pal: Pal,
    hex_now: u32,
    get: impl Fn(&State) -> u32 + Copy + 'static,
    apply: impl Fn(&mut State, u32) + Copy + 'static,
) -> El {
    let mut c = col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(
                    el()
                        .w(30.0)
                        .h(30.0)
                        .radius(10.0)
                        .fill(from_hex(hex_now))
                        .border(1.0, pal.border),
                )
                .child(text(title.to_string()).font(T_LABEL).color(pal.text))
                .child(
                    text(format!("#{:06X}", hex_now & 0xFF_FFFF))
                        .font(T_MONO)
                        .color(pal.muted),
                ),
        );
    for (ch, name, shift) in [("r", "R", 16u32), ("g", "G", 8u32), ("b", "B", 0u32)] {
        let val = (hex_now >> shift) & 255;
        let dec = move |s: &mut State| {
            let h = get(s);
            let cur = (h >> shift) & 255;
            let nv = cur.saturating_sub(16);
            apply(s, (h & !(255u32 << shift)) | (nv << shift));
        };
        let inc = move |s: &mut State| {
            let h = get(s);
            let cur = (h >> shift) & 255;
            let nv = (cur + 16).min(255);
            apply(s, (h & !(255u32 << shift)) | (nv << shift));
        };
        c = c.child(stepper(
            format!("{key}-{ch}").as_str(),
            name,
            format!("{val}"),
            pal,
            dec,
            inc,
        ));
    }
    c
}

/// Пресеты цвета частиц (0 = авто по теме) + свои RGB — для любой сферы.
fn color_chips(prefix: &'static str, current: u32, pal: Pal) -> El {
    let mut r = row().gap(6.0).flex_wrap();
    for (hexv, cname) in [
        (0u32, "Авто"),
        (0xF2F6FF, "Белый"),
        (0x6FA8FF, "Голубой"),
        (0xB48CFF, "Сиреневый"),
        (0x7FE8C8, "Мятный"),
        (0xFF8FB3, "Розовый"),
        (0xFFD166, "Золотой"),
    ] {
        r = r.child(
            chip(format!("{prefix}-c-{hexv}"), cname, current == hexv, pal).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    if prefix == "sp" {
                        s.sphere.color_hex = hexv;
                    } else {
                        s.dot_sphere.color_hex = hexv;
                    }
                    s.persist_settings();
                    tx.instant();
                },
            ),
        );
    }
    r
}

fn section(label: &str, pal: Pal) -> El {
    el()
        .w_full()
        .pt(6.0)
        .child(text(label.to_uppercase()).font(T_CAP).color(pal.muted))
}

// ---------------------------------------------------------------------------
// Шапка, проекты
// ---------------------------------------------------------------------------

fn tab_btn(idx: usize, label: &'static str, d: &'static str, active: bool, pal: Pal) -> El {
    let ink = if active { pal.text } else { pal.muted };
    el()
        .key(format!("tab-{idx}"))
        .role("tab")
        .label(label)
        .checked(active)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(32.0)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .justify_center()
        .radius(10.0)
        .fill(if active { pal.accent.alpha(0.16) } else { Color::TRANSPARENT })
        .border(1.0, if active { pal.accent.alpha(0.45) } else { Color::TRANSPARENT })
        .hover_fill(pal.surface2)
        .child(icon_stroke(d, ink, 14.0))
        .child(text(label).font(T_LABEL).color(ink))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.set_tab(idx);
            if idx == 0 {
                // на вкладке «Общее» прокрутить полосу проектов к активному чипу
                tx.scroll_into_view(format!("proj-wrap-{}", s.project));
            }
            tx.instant();
        })
}

fn header(s: &State, pal: Pal, show_tabs: bool) -> El {
    let logo_shape = Shape::new()
        .view_box(24.0, 24.0)
        .fill_svg(IC_STAR, pal.accent);
    let logo = el()
        .size(36.0, 36.0)
        .center()
        .radius(10.0)
        .fill(pal.surface2)
        .child(canvas(logo_shape).size(20.0, 20.0));
    // Невидимая распорка той же ширины, что логотип, — чтобы вкладки стояли ровно по центру.
    // (обычный `spacer()` растягивается флексом — берём фиксированный el)
    let balance = el().w(36.0).h(36.0);
    let mut r = row().key("header").w_full().gap(10.0).items_center().child(logo);
    if show_tabs {
        r = r.child(spacer()).child(
            row()
                .key("tabs-inline")
                .gap(2.0)
                .padding(3.0)
                .radius(13.0)
                .fill(pal.surface.alpha(0.85))
                .border(1.0, pal.border)
                .child(tab_btn(0, "Общее", IC_MIC, s.tab == 0, pal))
                .child(tab_btn(1, "Записи", IC_CLOCK, s.tab == 1, pal))
                .child(tab_btn(2, "Настройки", IC_GEAR, s.tab == 2, pal)),
        ).child(spacer()).child(balance);
    } else {
        r = r.child(spacer());
    }
    r
}

fn projects_row(s: &State, pal: Pal) -> El {
    // Чипы проектов — в горизонтально прокручиваемой полосе (можно листать мышью/пальцем);
    // «+ Папка…» и карандаш остаются на месте справа.
    let mut chips = row()
        .key("projects")
        .w_full()
        .h(32.0)
        .gap(8.0)
        .items_center()
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(26.0);
    for (i, p) in s.projects.iter().enumerate() {
        let name = store::project_name(p);
        let active = i == s.project;
        let key = format!("proj-{i}");
        let label = name.clone();
        let mut ch = chip(key, "", active, pal);
        if active {
            ch = ch.child(icon_stroke(IC_FOLDER, Color::WHITE, 14.0));
        }
        ch = ch.child(
            text(label)
                .font(T_LABEL)
                .color(if active { Color::WHITE } else { pal.muted }),
        );
        chips = chips.child(
            el()
                .key(format!("proj-wrap-{i}"))
                .shrink()
                .child(ch.on_press(move |s: &mut State, tx: &mut Tx| {
                    s.switch_project(i);
                    tx.instant();
                })),
        );
    }
    let chips_scroll = el()
        .key("projects-scroll")
        .grow(1.0)
        .min_w(0.0)
        .h(32.0)
        .child(chips);
    let add_chip = chip("proj-add", "+ Папка…", false, pal)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.pick_project(tx);
            tx.instant();
        });
    let pencil = el()
        .key("proj-edit")
        .role("button")
        .label("Переименовать или удалить проект")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(28.0, 28.0)
        .center()
        .radius(8.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(pal.surface2)
        .child(icon_stroke(IC_PENCIL, pal.muted, 15.0))
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.begin_edit_project(s.project);
            tx.instant();
        });
    let chips_row = row()
        .key("projects-row")
        .w_full()
        .gap(8.0)
        .items_center()
        .child(chips_scroll)
        .child(add_chip)
        .child(pencil);

    let mut block = col().key("projects-block").w_full().gap(6.0).child(chips_row);

    if let Some(idx) = s.editing_project {
        let mut edit_row = row()
            .gap(6.0)
            .center_y()
            .child(
                text_input(&s.project_name_edit, type_::BODY)
                    .key("proj-rename")
                    .label("Новое имя проекта")
                    .single_line()
                    .color(pal.text)
                    .h(32.0)
                    .px(8.0)
                    .py(6.0)
                    .radius(8.0)
                    .fill(pal.surface)
                    .border(1.0, pal.border)
                    .on_edit(|s: &mut State| &mut s.project_name_edit)
                    .on_submit(|s: &mut State, tx: &mut Tx| {
                        s.commit_edit_project();
                        tx.instant();
                    }),
            )
            .child(btn("proj-save", "Сохранить", true, pal).on_press(|s: &mut State, tx: &mut Tx| {
                s.commit_edit_project();
                tx.instant();
            }))
            .child(btn("proj-del", "Удалить", false, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                s.delete_project(idx);
                tx.instant();
            }))
            .child(btn("proj-cancel", "Отмена", false, pal).on_press(|s: &mut State, tx: &mut Tx| {
                s.cancel_edit_project();
                tx.instant();
            }));
        block = block.child(el().w_full().grow(1.0).child(edit_row));
    }

    if let Some(edit) = &s.new_project {
        let row_new = row()
            .gap(6.0)
            .center_y()
            .child(
                text_input(edit, type_::BODY)
                    .key("proj-new")
                    .label("Имя папки проекта")
                    .single_line()
                    .placeholder("Например, Встречи", pal.muted)
                    .color(pal.text)
                    .h(32.0)
                    .px(8.0)
                    .py(6.0)
                    .radius(8.0)
                    .fill(pal.surface)
                    .border(1.0, pal.border)
                    .on_edit(|s: &mut State| s.new_project.as_mut().unwrap())
                    .on_submit(|s: &mut State, tx: &mut Tx| {
                        s.create_project_from_input();
                        tx.instant();
                    }),
            )
            .child(btn("proj-new-ok", "Создать", true, pal).on_press(|s: &mut State, tx: &mut Tx| {
                s.create_project_from_input();
                tx.instant();
            }))
            .child(btn("proj-new-cancel", "Отмена", false, pal).on_press(|s: &mut State, tx: &mut Tx| {
                s.cancel_new_project();
                tx.instant();
            }));
        block = block.child(el().w_full().grow(1.0).child(row_new));
    }

    block
}

// ---------------------------------------------------------------------------
// Вкладка «Общее»: визуализация, таймер, живая расшифровка, кнопки записи
// ---------------------------------------------------------------------------

fn home_page(s: &State, pal: Pal) -> El {
    let recording = s.is_recording();
    let paused = s.is_rec_paused();
    let elapsed = s.recording.as_ref().map(|r| r.elapsed).unwrap_or(0.0);

    let mut page = col().key("page-home").w_full().grow(1.0).min_h(0.0).gap(6.0).items_center();

    // визуализация теперь фон всего экрана (без рамки); здесь только резерв высоты,
    // чтобы таймер и кнопки стояли на своих местах поверх частиц
    if s.vis_mode != VisMode::None {
        page = page.child(spacer().grow(1.0).min_h(0.0));
    } else {
        page = page.child(spacer().h(120.0));
    }

    // таймер + статус
    page = page.child(
        text(fmt_elapsed(if recording { elapsed } else { 0.0 }))
            .font(T_TIMER)
            .color(if recording { pal.text } else { pal.muted }),
    );
    let (dot_col, status) = if recording && !paused {
        (pal.accent, "Идёт запись")
    } else if recording && paused {
        (pal.muted, "Пауза")
    } else {
        (pal.muted, "Готов к записи")
    };
    page = page.child(
        row()
            .gap(7.0)
            .center_y()
            .child(disc(dot_col, 8.0))
            .child(text(status).font(T_LABEL).color(pal.muted)),
    );

    page = page.child(spacer().grow(1.0).min_h(8.0));

    // живaя расшифровка — всплывающая карточка над кнопкой
    if recording {
        let live_text = s
            .live
            .as_ref()
            .map(|l| l.text.trim().to_string())
            .unwrap_or_default();
        let empty = live_text.is_empty();
        let shown = if empty { "Слушаю…".to_string() } else { live_text };
        let card = col()
            .key("live-card")
            .w(390.0)
            .px(12.0)
            .py(9.0)
            .radius(14.0)
            .border(1.5, pal.accent.alpha(0.65))
            .child(
                text(shown)
                    .font(T_BODY)
                    .color(if empty { pal.muted } else { pal.text })
                    .wrap()
                    .max_lines(5)
                    // показываем последние 5 строк (хвост), начало сворачивается в «…»
                    .elide_head(),
            );
        page = page.child(frost(card, s.blur, pal.surface.alpha(0.72)));
    } else {
        page = page.child(spacer().h(64.0));
    }

    // кнопки управления записью
    let icon: El = if recording && !paused {
        icon_fill(PAUSE_D, pal.accent, 26.0)
    } else if recording && paused {
        icon_fill(PLAY_D, pal.accent, 28.0)
    } else {
        icon_stroke(IC_MIC, pal.accent, 26.0)
    };
    let rec_btn = el()
        .key("rec-btn")
        .role("button")
        .label(if recording { "Пауза / продолжить запись" } else { "Начать запись" })
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(70.0, 70.0)
        .center()
        .radius(35.0)
        .fill(Color::TRANSPARENT)
        .border(2.0, pal.accent)
        .hover_fill(pal.accent.alpha(0.10))
        .press_fill(pal.accent.alpha(0.16))
        .child(icon)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.toggle_record();
            tx.instant();
        });

    let mut controls = row().key("controls").gap(16.0).items_center().justify_center().child(rec_btn);
    if recording {
        let id = s.recording.as_ref().map(|r| r.id.clone()).unwrap_or_default();
        let stop_shape = Shape::new()
            .view_box(24.0, 24.0)
            .fill_svg(STOP_D, pal.accent);
        let _ = id;
        controls = controls.child(
            el()
                .key("stop-btn")
                .role("button")
                .label("Остановить и сохранить запись")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(52.0, 52.0)
                .center()
                .radius(14.0)
                .fill(pal.accent.alpha(0.10))
                .border(1.5, pal.accent.alpha(0.55))
                .hover_fill(pal.accent.alpha(0.18))
                .press_fill(pal.accent.alpha(0.24))
                .child(canvas(stop_shape).size(18.0, 18.0))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.stop_recording();
                    tx.instant();
                }),
        );
    }
    page = page.child(controls);

    if !recording {
        page = page.child(
            text("Нажмите, чтобы начать запись")
                .font(T_LABEL)
                .color(pal.muted),
        );
    }

    if let Some(scan) = &s.scan {
        page = page.child(
            text(format!("Сканирование: {} ({}/{})", scan.name, scan.done, scan.total))
                .font(T_LABEL)
                .color(pal.muted)
                .truncate(),
        );
    }

    page
}

// ---------------------------------------------------------------------------
// Вкладка «Записи»: поиск + список
// ---------------------------------------------------------------------------

fn item_card(s: &State, item: &Item, pal: Pal) -> El {
    let id = item.id.clone();
    let title = item.title.clone();
    let mut meta = format!("{} · {}", fmt_duration(item.duration), fmt_date(item.created_at));
    let tr = item.transcript();
    if let Some(tr) = tr {
        let words = tr.text.split_whitespace().count();
        if words > 0 {
            meta.push_str(&format!(" · {words} {}", plural_words(words)));
        }
    }
    let snippet_text = match tr {
        Some(tr) if !tr.text.trim().is_empty() => snippet(&tr.text, 110),
        _ => "Текста нет".to_string(),
    };
    let busy = s.jobs.contains_key(&item.id);
    let err = s.errors.get(&item.id).cloned();

    let mut body = col()
        .w_full()
        .gap(3.0)
        .child(text(title).font(T_H2).color(pal.text).truncate())
        .child(text(meta).font(T_LABEL).color(pal.muted).truncate())
        .child(
            text(if busy {
                "распознаётся…".to_string()
            } else {
                snippet_text
            })
            .font(T_BODY)
            .color(if tr.is_some() && !busy { pal.muted } else { pal.muted })
            .truncate(),
        );
    if let Some(e) = err {
        body = body.child(text(format!("Ошибка: {e}")).font(T_LABEL).color(pal.danger).truncate());
    }

    el()
        .key(format!("card-{id}"))
        .role("option")
        .label(item.title.clone())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(14.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .hover_fill(pal.surface2)
        .press_fill(pal.surface2)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.open_detail(&id);
            tx.instant();
        })
        .child(body)
}

fn records_page(s: &State, pal: Pal) -> El {
    let mut page = col().key("page-records").w_full().grow(1.0).min_h(0.0).gap(10.0);

    page = page.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .px(10.0)
            .h(40.0)
            .radius(12.0)
            .fill(pal.surface)
            .border(1.0, pal.border)
            .child(icon_stroke(IC_SEARCH, pal.muted, 16.0))
            .child(
                text_input(&s.search, type_::BODY)
                    .key("search")
                    .label("Поиск по записям")
                    .single_line()
                    .placeholder("Поиск по названию и тексту…", pal.muted)
                    .color(pal.text)
                    .h(32.0)
                    .grow(1.0)
                    .px(0.0)
                    .py(4.0)
                    .fill(Color::TRANSPARENT)
                    .on_edit(|s: &mut State| &mut s.search),
            ),
    );

    let items = s.filtered();
    let mut list = col().key("list").w_full().gap(8.0).px(0.0).py(2.0);
    if items.is_empty() {
        list = list.child(
            el().w_full().pt(30.0).center().child(
                text(if s.items.is_empty() {
                    "Записей пока нет — начните запись или импортируйте файл"
                } else {
                    "Ничего не найдено"
                })
                .font(T_BODY)
                .color(pal.muted),
            ),
        );
    } else {
        for it in &items {
            list = list.child(item_card(s, it, pal));
        }
    }
    page = page.child(
        col()
            .key("list-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(list),
    );
    page
}

// ---------------------------------------------------------------------------
// Нижнее плавающее меню (2 вкладки)
// ---------------------------------------------------------------------------

#[cfg(target_os = "android")]
fn tab_bar(s: &State, pal: Pal) -> El {
    row()
        .key("tabbar-wrap")
        .w_full()
        .items_center()
        .justify_center()
        .pb(10.0)
        .child(frost(
            row()
                .key("tabbar")
                .gap(3.0)
                .padding(4.0)
                .radius(16.0)
                .border(1.0, pal.border)
                .child(tab_btn(0, "Общее", IC_MIC, s.tab == 0, pal))
                .child(tab_btn(1, "Записи", IC_CLOCK, s.tab == 1, pal))
                .child(tab_btn(2, "Настройки", IC_GEAR, s.tab == 2, pal)),
            s.blur,
            pal.surface.alpha(0.80),
        ))
}

// ---------------------------------------------------------------------------
// Шторка записи (плеер с волной + текст)
// ---------------------------------------------------------------------------

fn waveform_el(s: &State, pal: Pal) -> El {
    let peaks: Vec<f32> = s
        .player
        .as_ref()
        .map(|p| p.waveform().to_vec())
        .unwrap_or_default();
    let progress = s.player.as_ref().map(|p| p.progress()).unwrap_or(0.0);
    let accent = pal.accent;
    let accent2 = pal.accent2;
    let muted = pal.muted;
    let wf = canvas_with(move |[w, h], _scale| {
        let mut sh = Shape::new();
        let n = peaks.len().max(1);
        let step = w / n as f32;
        let bw = (step * 0.62).max(1.4);
        let mid = h / 2.0;
        for (i, &pk) in peaks.iter().enumerate() {
            let bh = (pk * (h - 12.0)).max(3.0);
            let x = i as f32 * step + (step - bw) / 2.0;
            let played = (i as f32 + 0.5) / n as f32 <= progress;
            let col = if played {
                let k = i as f32 / n as f32;
                Color {
                    r: accent.r + (accent2.r - accent.r) * k,
                    g: accent.g + (accent2.g - accent.g) * k,
                    b: accent.b + (accent2.b - accent.b) * k,
                    a: 0.95,
                }
            } else {
                muted.alpha(0.36)
            };
            sh = sh.rounded_rect([x, mid - bh / 2.0, bw, bh], bw / 2.0, col);
        }
        if progress > 0.0005 {
            let px = (progress * w).clamp(1.5, w - 1.5);
            sh = sh.rounded_rect([px - 1.0, 2.0, 2.0, h - 4.0], 1.0, Color::WHITE.alpha(0.85));
        }
        sh
    });
    wf.key("wave")
        .w_full()
        .h(64.0)
        .radius(12.0)
        .fill(pal.bg)
        .border(1.0, pal.border)
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| {
            if matches!(d.phase, Phase::Down | Phase::Move) && d.w > 0.0 {
                if let Some(p) = &s.player {
                    p.seek_frac((d.x / d.w).clamp(0.0, 1.0));
                }
                tx.instant();
            }
        })
}

fn detail_sheet(s: &State, item: &Item, pal: Pal) -> El {
    let id = item.id.clone();
    let player = s.player.as_ref();
    let playing = player.is_some_and(|p| p.is_playing());
    let pos = player.map(|p| p.position()).unwrap_or(0.0);
    let dur = player.map(|p| p.duration()).unwrap_or(item.duration);
    let speed = player.map(|p| p.speed()).unwrap_or(1.0);

    let tr = item.transcript();
    let has_text = tr.is_some_and(|t| !t.text.trim().is_empty());
    let words = tr.map(|t| t.text.split_whitespace().count()).unwrap_or(0);
    let lang_name = tr
        .and_then(|t| LANGS.iter().find(|(c, _)| *c == t.lang).map(|(_, n)| *n))
        .unwrap_or("—");
    let meta = format!(
        "{} · {} · {} · {}",
        fmt_duration(item.duration),
        fmt_date(item.created_at),
        store::project_name(&s.project_root()),
        if words > 0 {
            format!("{words} {}", plural_words(words))
        } else {
            "текста нет".to_string()
        }
    );

    // шапка
    let mut sheet_body = col().w_full().gap(12.0);
    sheet_body = sheet_body.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(text(item.title.clone()).font(T_H1).color(pal.text).grow(1.0).truncate())
            .child(
                icon_btn("detail-close", IC_CLOSE, pal).on_press(|s: &mut State, tx: &mut Tx| {
                    s.close_detail();
                    tx.instant();
                }),
            ),
    );
    sheet_body = sheet_body.child(text(meta).font(T_LABEL).color(pal.muted).truncate());

    // заголовок-переименование
    sheet_body = sheet_body.child(
        text_input(&s.title_edit, type_::BODY)
            .key("detail-title")
            .label("Название записи")
            .single_line()
            .color(pal.text)
            .h(32.0)
            .px(8.0)
            .py(5.0)
            .radius(8.0)
            .fill(pal.surface2)
            .border(1.0, pal.border)
            .on_edit(|s: &mut State| &mut s.title_edit),
    );

    // плеер: кнопка · −5с/+5с · время
    let play_icon = if playing {
        icon_fill(PAUSE_D, Color::WHITE, 18.0)
    } else {
        icon_fill(PLAY_D, Color::WHITE, 20.0)
    };
    let id_play = id.clone();
    let pbtn = el()
        .key("p-toggle")
        .role("button")
        .label(if playing { "Пауза" } else { "Слушать" })
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(44.0, 44.0)
        .center()
        .radius(22.0)
        .fill(pal.accent)
        .hover_fill(pal.accent.brightness(1.08))
        .press_fill(pal.accent.brightness(0.92))
        .child(play_icon)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.toggle_play(&id_play);
            tx.instant();
        });

    let skip = |sp: f32| -> El {
        el()
            .key(format!("skip-{sp}"))
            .role("button")
            .label(if sp < 0.0 { "Назад на 5 секунд" } else { "Вперёд на 5 секунд" })
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(34.0, 34.0)
            .center()
            .radius(10.0)
            .fill(pal.surface2)
            .border(1.0, pal.border)
            .hover_fill(pal.surface2.brightness(1.15))
            .child(text(if sp < 0.0 { "−5с" } else { "+5с" }).font(T_LABEL).color(pal.text))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(p) = &s.player {
                    p.seek_by(sp);
                }
                tx.instant();
            })
    };

    sheet_body = sheet_body.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(pbtn)
            .child(skip(-5.0))
            .child(skip(5.0))
            .child(spacer())
            .child(
                text(format!("{} / {}", fmt_duration(pos), fmt_duration(dur)))
                    .font(T_MONO)
                    .color(pal.text),
            ),
    );

    sheet_body = sheet_body.child(waveform_el(s, pal));

    // скорости
    let mut speeds = row().w_full().gap(5.0).center_y();
    speeds = speeds.child(text("Скорость").font(T_LABEL).color(pal.muted));
    for sp in [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
        let active = (speed - sp).abs() < 0.01;
        let label = if (sp.fract()).abs() < 0.001 {
            format!("{}×", sp as i32)
        } else {
            format!("{sp}×")
        };
        speeds = speeds.child(
            chip(format!("spd-{sp}"), &label, active, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(p) = &s.player {
                    p.set_speed(sp);
                }
                s.notify(format!("Скорость {label}"));
                tx.instant();
            }),
        );
    }
    sheet_body = sheet_body.child(speeds);

    // действия
    let id_retranscribe = id.clone();
    let ai_busy = s.jobs.get(&id).is_some_and(|j| j.stage.starts_with("ИИ"));
    let busy = s.jobs.contains_key(&id) && !ai_busy;
    let stage = s.jobs.get(&id).map(|j| (j.stage.clone(), j.frac));
    let text_for_copy = tr.map(|t| t.text.clone()).unwrap_or_default();
    let id_delete = id.clone();
    let mut actions = row().w_full().gap(6.0).flex_wrap();
    actions = actions.child(
        if busy {
            btn("d-cancel", "Отменить распознавание", false, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                s.cancel_job(&id_retranscribe);
                tx.instant();
            })
        } else {
            btn("d-retranscribe", "Перетранскрибировать", false, pal).child(icon_stroke(IC_REFRESH, pal.muted, 14.0))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.start_transcribe(&id_retranscribe);
                    tx.instant();
                })
        },
    );
    actions = actions.child(
        btn("d-copy", "Копировать", false, pal)
            .child(icon_stroke(IC_COPY, pal.muted, 14.0))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.copy(text_for_copy.clone());
                s.notify("Текст скопирован");
                tx.instant();
            }),
    );
    actions = actions.child(
        btn("d-delete", "Удалить", false, pal)
            .child(icon_stroke(IC_TRASH, pal.danger, 14.0))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.delete_item(&id_delete);
                s.close_detail();
                s.notify("Запись удалена");
                tx.instant();
            }),
    );
    sheet_body = sheet_body.child(actions);

    if busy {
        let (st, frac) = stage.clone().unwrap_or(("распознаётся…".into(), None));
        let pct = frac.map(|f| format!(" · {}%", (f * 100.0).round() as i32)).unwrap_or_default();
        sheet_body = sheet_body.child(text(format!("{st}{pct}")).font(T_LABEL).color(pal.accent));
    }

    // вкладки карточки: оригинал + результаты ИИ-действий
    let results = &item.ai_results;
    let cur_tab = s.detail_tab.min(results.len());
    let mut tabs = row().w_full().gap(6.0).center_y().flex_wrap();
    tabs = tabs.child(chip("dt-orig", "Оригинал", cur_tab == 0, pal).on_press(
        |s: &mut State, tx: &mut Tx| {
            s.detail_tab = 0;
            s.ai_editing = false;
            s.tr_editing = false;
            tx.instant();
        },
    ));
    for (i, r) in results.iter().enumerate() {
        let idx = i;
        tabs = tabs.child(chip(format!("dt-{idx}"), &r.action, cur_tab == idx + 1, pal).on_press(
            move |s: &mut State, tx: &mut Tx| {
                s.detail_tab = idx + 1;
                s.ai_editing = false;
                s.tr_editing = false;
                tx.instant();
            },
        ));
    }
    if ai_busy {
        let st = stage.as_ref().map(|x| x.0.clone()).unwrap_or_default();
        tabs = tabs.child(text(st).font(T_LABEL).color(pal.accent));
    }
    sheet_body = sheet_body.child(tabs);

    // быстрые ИИ-действия (кнопки по одной на действие из настроек)
    if has_text && !s.ai_actions.is_empty() {
        let mut acts = row().w_full().gap(6.0).flex_wrap().center_y();
        acts = acts.child(text("ИИ:".to_string()).font(T_LABEL).color(pal.muted));
        for (i, a) in s.ai_actions.iter().enumerate() {
            let id_act = id.clone();
            acts = acts.child(btn(format!("ai-act-{i}"), &a.name, false, pal).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    s.start_ai_idx(&id_act, i);
                    tx.instant();
                },
            ));
        }
        sheet_body = sheet_body.child(acts);
    }

    if cur_tab == 0 {
        sheet_body = sheet_body.child(section(&format!("Текст · {lang_name}"), pal));
        let id_tr_edit = id.clone();
        let id_tr_save = id.clone();
        if s.tr_editing {
            sheet_body = sheet_body.child(
                text_input(&s.tr_edit, type_::BODY)
                    .key("tr-edit")
                    .label("Оригинальный текст (ручное редактирование)")
                    .color(pal.text)
                    .h(230.0)
                    .px(8.0)
                    .py(6.0)
                    .radius(10.0)
                    .fill(pal.surface2)
                    .border(1.0, pal.border)
                    .on_edit(|s: &mut State| &mut s.tr_edit),
            );
            sheet_body = sheet_body.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .child(
                        btn("tr-save", "Сохранить", true, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                            s.save_tr_edit(&id_tr_save);
                            tx.instant();
                        }),
                    )
                    .child(
                        btn("tr-cancel", "Отмена", false, pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.tr_editing = false;
                            tx.instant();
                        }),
                    ),
            );
        } else if has_text {
            let body_text = tr.map(|t| t.text.clone()).unwrap_or_default();
            sheet_body = sheet_body.child(
                col()
                    .key("detail-text")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(text(body_text).font(T_BODY).color(pal.text).wrap().selectable(true)),
            );
            sheet_body = sheet_body.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .child(
                        btn("tr-edit-btn", "Редактировать текст", false, pal).on_press(
                            move |s: &mut State, tx: &mut Tx| {
                                s.start_tr_edit(&id_tr_edit);
                                tx.instant();
                            },
                        ),
                    ),
            );
        } else {
            sheet_body = sheet_body.child(
                text("Текста ещё нет. Нажмите «Перетранскрибировать» — распознавание идёт на устройстве, без интернета.")
                    .font(T_BODY)
                    .color(pal.muted)
                    .wrap(),
            );
        }
    } else {
        let r_idx = cur_tab - 1;
        let r = &results[r_idx];
        sheet_body = sheet_body.child(section(
            &format!("{} · {}", r.action, if r.model.trim().is_empty() { "ИИ" } else { &r.model }),
            pal,
        ));
        let id_save = id.clone();
        let id_edit = id.clone();
        let id_regen = id.clone();
        let id_del = id.clone();
        if s.ai_editing {
            sheet_body = sheet_body.child(
                text_input(&s.ai_edit, type_::BODY)
                    .key("ai-edit")
                    .label("Markdown-итог (редактируется)")
                    .color(pal.text)
                    .h(230.0)
                    .px(8.0)
                    .py(6.0)
                    .radius(10.0)
                    .fill(pal.surface2)
                    .border(1.0, pal.border)
                    .on_edit(|s: &mut State| &mut s.ai_edit),
            );
            sheet_body = sheet_body.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .child(
                        btn("ai-save", "Сохранить", true, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                            s.save_ai_edit(&id_save, r_idx);
                            tx.instant();
                        }),
                    )
                    .child(
                        btn("ai-cancel", "Отмена", false, pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.ai_editing = false;
                            tx.instant();
                        }),
                    ),
            );
        } else {
            let md = r.text.clone();
            let md_copy = md.clone();
            sheet_body = sheet_body.child(
                col()
                    .key("detail-ai")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(md_view(&md, pal, Some((&id, r_idx)))),
            );
            sheet_body = sheet_body.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        btn("ai-edit-btn", "Редактировать", false, pal).on_press(
                            move |s: &mut State, tx: &mut Tx| {
                                s.start_ai_edit(&id_edit, r_idx);
                                tx.instant();
                            },
                        ),
                    )
                    .child(
                        btn("ai-regen", "Перегенерировать", false, pal).on_press(
                            move |s: &mut State, tx: &mut Tx| {
                                s.regenerate_ai(&id_regen, r_idx);
                                tx.instant();
                            },
                        ),
                    )
                    .child(
                        btn("ai-copy", "Копировать", false, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                            tx.copy(md_copy.clone());
                            s.notify("Итог скопирован");
                            tx.instant();
                        }),
                    )
                    .child(
                        btn("ai-del", "Удалить результат", false, pal).on_press(
                            move |s: &mut State, tx: &mut Tx| {
                                s.delete_ai_result(&id_del, r_idx);
                                tx.instant();
                            },
                        ),
                    ),
            );
        }
    }

    // scrim + сама шторка
    let mut scrim = el()
        .key("scrim-detail")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::BLACK.alpha(0.20))
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.close_detail();
            tx.instant();
        });
    scrim = scrim.child(frost(
        el()
            .key("detail-sheet")
            .pin(Some(0.0), Some(40.0), Some(0.0), Some(0.0))
            .border(1.0, pal.border)
            .radius(20.0)
            .px(18.0)
            .pt(14.0)
            .pb(14.0)
            // клики по самой карточке (фон, текст, волна) не должны закрывать её
            .on_press(|_s: &mut State, _tx: &mut Tx| {})
            .child(sheet_body),
        s.blur_detail,
        pal.surface.alpha(0.74),
    ));
    scrim
}

// ---------------------------------------------------------------------------
// Шторка настроек
// ---------------------------------------------------------------------------

fn theme_card(id: &'static str, name: &str, active: bool, pal: Pal, own: Pal) -> El {
    let sw = |c: Color| -> El { canvas(Shape::new().rounded_rect([0.0, 0.0, 14.0, 14.0], 4.0, c)).size(14.0, 14.0) };
    el()
        .key(format!("theme-{id}"))
        .role("option")
        .label(name)
        .checked(active)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .px(10.0)
        .py(9.0)
        .gap(7.0)
        .radius(14.0)
        .fill(pal.surface2)
        .border(if active { 1.5 } else { 1.0 }, if active { pal.accent } else { pal.border })
        .hover_fill(pal.surface2.brightness(1.12))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.set_theme(id);
            tx.instant();
        })
        .child(
            row()
                .gap(4.0)
                .child(sw(own.bg))
                .child(sw(own.surface))
                .child(sw(own.accent))
                .child(sw(own.accent2)),
        )
        .child(text(name).font(T_LABEL).color(pal.text))
}

fn settings_page(s: &State, pal: Pal) -> El {
    let mut body = col().w_full().gap(10.0);

    // подвкладки настроек: Общие / ИИ / Темы / Визуализация
    let mut stabs = row().w_full().gap(6.0).flex_wrap();
    for (id, label, idx) in [
        ("st-common", "Общие", 0u8),
        ("st-ai", "ИИ", 1),
        ("st-themes", "Темы", 2),
        ("st-vis", "Визуализация", 3),
    ] {
        stabs = stabs.child(
            chip(id, label, s.settings_tab == idx, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                s.set_settings_tab(idx);
                tx.instant();
            }),
        );
    }
    body = body.child(stabs);

    if s.settings_tab == 0 {
    // раскладка (на десктопе): обычная или длинный режим
    #[cfg(not(target_os = "android"))]
    {
        body = body.child(section("Раскладка окна", pal));
        body = body.child(
            col().w_full().gap(6.0)
                .child(row().gap(6.0)
                    .child(chip("wide-off", "Обычная", !s.wide, pal).on_press(|s: &mut State, tx: &mut Tx| {
                        s.set_wide(false);
                        tx.instant();
                    }))
                    .child(chip("wide-on", "Длинный режим", s.wide, pal).on_press(|s: &mut State, tx: &mut Tx| {
                        s.set_wide(true);
                        tx.instant();
                    })))
                .child(text("Длинный режим: «Общее» слева, «Записи» и «Настройки» — вкладками справа (окно шире 700 pt).")
                    .font(T_LABEL).color(pal.muted).wrap()),
        );
    }

    // эффект стекла
    body = body.child(section("Эффекты", pal));
    body = body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(stepper(
                "glass-blur",
                "Размытие стекла (окна)",
                format!("{:.0}", s.blur),
                pal,
                |s| s.blur = (s.blur - 3.0).max(0.0),
                |s| s.blur = (s.blur + 3.0).max(0.0),
            ))
            .child(stepper(
                "glass-blur-detail",
                "Размытие стекла (карточка записи)",
                format!("{:.0}", s.blur_detail),
                pal,
                |s| s.blur_detail = (s.blur_detail - 3.0).max(0.0),
                |s| s.blur_detail = (s.blur_detail + 3.0).max(0.0),
            )),
    );

    // проект
    body = body.child(section("Проект", pal));
    body = body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(text(store::project_name(&s.project_root())).font(T_LABEL).color(pal.text))
            .child(
                text(s.project_root().display().to_string())
                    .font(T_LABEL)
                    .color(pal.muted)
                    .truncate(),
            )
            .child(
                row()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        btn("set-import", "Импорт файлов", false, pal)
                            .child(icon_stroke(IC_IMPORT, pal.muted, 14.0))
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.pick_files(tx);
                                tx.instant();
                            }),
                    )
                    .child(
                        btn("set-scan", "Сканировать папку", false, pal)
                            .child(icon_stroke(IC_SCAN, pal.muted, 14.0))
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.scan_project();
                                s.notify("Сканирую папку проекта…");
                                tx.instant();
                            }),
                    ),
            ),
    );

        }

    if s.settings_tab == 2 {
    // темы
    body = body.child(section("Тема оформления", pal));
    let t_row = |a: (&'static str, &str), b: (&'static str, &str)| -> El {
        row()
            .w_full()
            .gap(8.0)
            .child(theme_card(a.0, a.1, s.theme == a.0, pal, palette(a.0)))
            .child(theme_card(b.0, b.1, s.theme == b.0, pal, palette(b.0)))
    };
    body = body.child(t_row(("neon", "Тёмная"), ("light", "Светлая")));
    body = body.child(t_row(("graphite", "Графит"), ("mint", "Мята")));
    body = body.child(t_row(("ocean", "Океан"), ("sunset", "Закат")));
    body = body.child(t_row(("violet", "Фиолетовая"), ("paper", "Бумага")));
    body = body.child(theme_card(
        "custom",
        "Своя тема",
        s.theme == "custom",
        pal,
        palette_custom(s.custom_bg, s.custom_accent),
    ));
    if s.theme == "custom" {
        let mut cc = col().w_full().gap(10.0);
        cc = cc.child(rgb_picker(
            "theme-bg",
            "Фон (RGB)",
            pal,
            s.custom_bg,
            |s| s.custom_bg,
            |s, h| s.custom_bg = h,
        ));
        cc = cc.child(rgb_picker(
            "theme-ac",
            "Акцент (RGB)",
            pal,
            s.custom_accent,
            |s| s.custom_accent,
            |s, h| s.custom_accent = h,
        ));
        body = body.child(cc);
    }

    }

    if s.settings_tab == 3 {
    // визуализация
    body = body.child(section("Визуализация", pal));
    body = body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(text("Анимация при записи").font(T_LABEL).color(pal.text))
            .child(
                row()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        chip("vis-sphere", "Сфера", s.vis_mode == VisMode::Sphere, pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_vis(VisMode::Sphere);
                                tx.instant();
                            }),
                    )
                    .child(
                        chip("vis-dots", "Сфера динамическая", s.vis_mode == VisMode::DotSphere, pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_vis(VisMode::DotSphere);
                                tx.instant();
                            }),
                    )
                    .child(
                        chip("vis-none", "Нет", s.vis_mode == VisMode::None, pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_vis(VisMode::None);
                                tx.instant();
                            }),
                    ),
            ),
    );
    // живое мини-превью: видно, как параметры влияют на визуализацию
    if s.vis_mode != VisMode::None {
        body = body.child(
            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    el()
                        .w(152.0)
                        .h(152.0)
                        .radius(18.0)
                        .clip_soft(18.0)
                        .border(1.0, pal.border)
                        .child(el().w(152.0).h(152.0).pixels(&s.preview)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .gap(4.0)
                        .child(text("Превью").font(T_LABEL).color(pal.text))
                        .child(
                            text("Живой просмотр: крутите параметры — сразу видно результат.".to_string())
                                .font(T_LABEL)
                                .color(pal.muted)
                                .wrap(),
                        ),
                ),
        );
    }

    // экспорт/импорт настроек сферы (JSON)
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .flex_wrap()
            .child(
                btn("vis-export", "Экспорт настроек сферы", false, pal).on_press(
                    |s: &mut State, tx: &mut Tx| s.export_vis(tx),
                ),
            )
            .child(
                btn("vis-import", "Импорт настроек сферы", false, pal).on_press(
                    |s: &mut State, tx: &mut Tx| s.import_vis(tx),
                ),
            ),
    );
    // параметры выбранной визуализации (без верхних ограничений — только разумный минимум)
    if s.vis_mode == VisMode::Sphere {
        body = body.child(section("Настройки сферы", pal));
        let sp = s.sphere;
        body = body.child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("Цвет".to_string()).font(T_LABEL).color(pal.text))
                .child(color_chips("sp", sp.color_hex, pal)),
        );
        body = body.child(rgb_picker(
            "sp-col",
            "Свой цвет (RGB)",
            pal,
            if sp.color_hex == 0 { 0xE8_F0FF } else { sp.color_hex },
            |s| if s.sphere.color_hex == 0 { 0xE8_F0FF } else { s.sphere.color_hex },
            |s, h| s.sphere.color_hex = h,
        ));
        body = body.child(col().w_full().gap(4.0)
            .child(stepper("sp-count", "Точек", format!("{:.0}", sp.count), pal,
                |s| s.sphere.count = (s.sphere.count - 250.0).max(0.0),
                |s| s.sphere.count = (s.sphere.count + 250.0).max(0.0)))
            .child(stepper("sp-size", "Размер сферы", format!("{:.2}", sp.size), pal,
                |s| s.sphere.size = (s.sphere.size - 0.02).max(0.0),
                |s| s.sphere.size = (s.sphere.size + 0.02).max(0.0)))
            .child(stepper("sp-dot", "Размер частиц", format!("{:.2}", sp.dot), pal,
                |s| s.sphere.dot = (s.sphere.dot - 0.1).max(0.0),
                |s| s.sphere.dot = (s.sphere.dot + 0.1).max(0.0)))
            .child(stepper("sp-bright", "Яркость", format!("{:.2}", sp.bright), pal,
                |s| s.sphere.bright = (s.sphere.bright - 0.1).max(0.0),
                |s| s.sphere.bright = (s.sphere.bright + 0.1).max(0.0)))
            .child(stepper("sp-spin", "Вращение", format!("{:.2}", sp.spin), pal,
                |s| s.sphere.spin -= 0.02,
                |s| s.sphere.spin += 0.02))
            .child(stepper("sp-wob", "Дрожание частиц", format!("{:.3}", sp.wobble), pal,
                |s| s.sphere.wobble = (s.sphere.wobble - 0.015).max(0.0),
                |s| s.sphere.wobble = (s.sphere.wobble + 0.015).max(0.0)))
            .child(stepper("sp-bass", "Раздувание басом", format!("{:.2}", sp.bass), pal,
                |s| s.sphere.bass = (s.sphere.bass - 0.04).max(0.0),
                |s| s.sphere.bass = (s.sphere.bass + 0.04).max(0.0)))
            .child(stepper("sp-react", "Чувствительность", format!("{:.2}", sp.react), pal,
                |s| s.sphere.react = (s.sphere.react - 0.25).max(0.0),
                |s| s.sphere.react = (s.sphere.react + 0.25).max(0.0)))
            .child(row().w_full().gap(6.0).items_center()
                .child(spacer())
                .child(btn("sp-reset", "Сбросить", false, pal).on_press(|s: &mut State, tx: &mut Tx| {
                    s.sphere = crate::vis::SphereParams::default();
                    s.persist_settings();
                    tx.instant();
                }))));
    }
    if s.vis_mode == VisMode::DotSphere {
        body = body.child(section("Настройки динамической сферы", pal));
        let d = s.dot_sphere;
        // дыхание: вкл/выкл
        body = body.child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("Дыхание".to_string()).font(T_LABEL).color(pal.text))
                .child(
                    row()
                        .gap(6.0)
                        .flex_wrap()
                        .child(
                            chip("ds-breath-on", "Вкл", d.animate_breath, pal).on_press(
                                |s: &mut State, tx: &mut Tx| {
                                    s.dot_sphere.animate_breath = true;
                                    s.persist_settings();
                                    tx.instant();
                                },
                            ),
                        )
                        .child(
                            chip("ds-breath-off", "Выкл", !d.animate_breath, pal).on_press(
                                |s: &mut State, tx: &mut Tx| {
                                    s.dot_sphere.animate_breath = false;
                                    s.persist_settings();
                                    tx.instant();
                                },
                            ),
                        ),
                ),
        );
        // цвет сферы
        let mut cchips = row().gap(6.0).flex_wrap();
        for (hexv, cname) in [
            (0u32, "Авто"),
            (0xF2F6FF, "Белый"),
            (0x6FA8FF, "Голубой"),
            (0xB48CFF, "Сиреневый"),
            (0x7FE8C8, "Мятный"),
            (0xFF8FB3, "Розовый"),
            (0xFFD166, "Золотой"),
        ] {
            cchips = cchips.child(
                chip(format!("ds-col-{hexv}"), cname, d.color_hex == hexv, pal).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        s.dot_sphere.color_hex = hexv;
                        s.persist_settings();
                        tx.instant();
                    },
                ),
            );
        }
        body = body.child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("Цвет".to_string()).font(T_LABEL).color(pal.text))
                .child(cchips),
        );
        body = body.child(rgb_picker(
            "ds-col",
            "Свой цвет (RGB)",
            pal,
            if d.color_hex == 0 { 0xE8_F0FF } else { d.color_hex },
            |s| if s.dot_sphere.color_hex == 0 { 0xE8_F0FF } else { s.dot_sphere.color_hex },
            |s, h| s.dot_sphere.color_hex = h,
        ));
        body = body.child(col().w_full().gap(8.0)
            .child(stepper_hint("ds-count", "Точек", format!("{:.0}", d.n_dots), pal,
                |s| s.dot_sphere.n_dots = (s.dot_sphere.n_dots - 500.0).max(0.0),
                |s| s.dot_sphere.n_dots = (s.dot_sphere.n_dots + 500.0).max(0.0),
                "Сколько частиц на сфере; больше — плотнее и мельче зерно."))
            .child(stepper_hint("ds-focal", "Масштаб (зум)", format!("{:.0}", d.focal), pal,
                |s| s.dot_sphere.focal = (s.dot_sphere.focal - 40.0).max(0.0),
                |s| s.dot_sphere.focal = (s.dot_sphere.focal + 40.0).max(0.0),
                "Размер сферы на экране: фокусное расстояние камеры."))
            .child(stepper_hint("ds-radius", "Радиус сферы", format!("{:.2}", d.radius), pal,
                |s| s.dot_sphere.radius = (s.dot_sphere.radius - 0.05).max(0.05),
                |s| s.dot_sphere.radius = (s.dot_sphere.radius + 0.05).max(0.05),
                "Радиус объёма в мировых единицах: влияет на перспективу и разлёт."))
            .child(stepper_hint("ds-camz", "Камера (Z)", format!("{:.2}", d.cam_z), pal,
                |s| s.dot_sphere.cam_z = (s.dot_sphere.cam_z - 0.1).max(0.3),
                |s| s.dot_sphere.cam_z = (s.dot_sphere.cam_z + 0.1).max(0.3),
                "Расстояние до камеры: больше — плоская картинка, меньше — сильнее перспектива."))
            .child(stepper_hint("ds-dotsize", "Размер точки", format!("{:.0}", d.dot_size), pal,
                |s| s.dot_sphere.dot_size = (s.dot_sphere.dot_size - 1.0).max(1.0),
                |s| s.dot_sphere.dot_size = (s.dot_sphere.dot_size + 1.0).max(1.0),
                "Радиус ядра светящегося пятна частицы, px."))
            .child(stepper_hint("ds-clarity", "Чёткость", format!("{:.2}", d.clarity), pal,
                |s| s.dot_sphere.clarity = (s.dot_sphere.clarity - 0.1).max(0.05),
                |s| s.dot_sphere.clarity = (s.dot_sphere.clarity + 0.1).max(0.05),
                "Острота пятна: больше — точки резче, меньше — мягкая дымка."))
            .child(stepper_hint("ds-dotgain", "Яркость точки", format!("{:.0}", d.dot_gain), pal,
                |s| s.dot_sphere.dot_gain = (s.dot_sphere.dot_gain - 10.0).max(0.0),
                |s| s.dot_sphere.dot_gain = (s.dot_sphere.dot_gain + 10.0).max(0.0),
                "Общая яркость свечения частиц."))
            .child(stepper_hint("ds-glow", "Свечение", format!("{:.0}", d.glow_gain), pal,
                |s| s.dot_sphere.glow_gain = (s.dot_sphere.glow_gain - 5.0).max(0.0),
                |s| s.dot_sphere.glow_gain = (s.dot_sphere.glow_gain + 5.0).max(0.0),
                "Дополнительный мягкий ореол вокруг каждой точки."))
            .child(stepper_hint("ds-spin", "Вращение", format!("{:.2}", d.spin), pal,
                |s| s.dot_sphere.spin -= 0.04,
                |s| s.dot_sphere.spin += 0.04,
                "Скорость вращения сферы вокруг оси (минус — в обратную сторону)."))
            .child(stepper_hint("ds-tilt", "Наклон оси", format!("{:.2}", d.tilt), pal,
                |s| s.dot_sphere.tilt -= 0.05,
                |s| s.dot_sphere.tilt += 0.05,
                "Наклон сферы к зрителю."))
            .child(stepper_hint("ds-depthlow", "Яркость задней части", format!("{:.2}", d.depth_low), pal,
                |s| s.dot_sphere.depth_low = (s.dot_sphere.depth_low - 0.05).max(0.0),
                |s| s.dot_sphere.depth_low = (s.dot_sphere.depth_low + 0.05).max(0.0),
                "Насколько ярки частицы на дальней стороне сферы."))
            .child(stepper_hint("ds-depthpow", "Градиент глубины", format!("{:.2}", d.depth_pow), pal,
                |s| s.dot_sphere.depth_pow = (s.dot_sphere.depth_pow - 0.1).max(0.05),
                |s| s.dot_sphere.depth_pow = (s.dot_sphere.depth_pow + 0.1).max(0.05),
                "Резкость перехода яркости от зада к переду."))
            .child(stepper_hint("ds-wobble", "Дрожание частиц", format!("{:.3}", d.wobble), pal,
                |s| s.dot_sphere.wobble = (s.dot_sphere.wobble - 0.015).max(0.0),
                |s| s.dot_sphere.wobble = (s.dot_sphere.wobble + 0.015).max(0.0),
                "Микроколебания частиц; при звуке усиливаются."))
            .child(stepper_hint("ds-audio", "Реакция на звук", format!("{:.2}", d.audio_gain), pal,
                |s| s.dot_sphere.audio_gain = (s.dot_sphere.audio_gain - 0.02).max(0.0),
                |s| s.dot_sphere.audio_gain = (s.dot_sphere.audio_gain + 0.02).max(0.0),
                "Насколько громкость раздувает сферу."))
            .child(stepper_hint("ds-btop", "Дыхание: раздутие", format!("{:.2}", d.breath_top), pal,
                |s| s.dot_sphere.breath_top = (((s.dot_sphere.breath_top - 0.02).max(0.01)) * 100.0).round() / 100.0,
                |s| s.dot_sphere.breath_top = (((s.dot_sphere.breath_top + 0.02).max(0.01)) * 100.0).round() / 100.0,
                "Максимальный радиус при вдохе (шаг 0.02; 1.0 — без раздутия)."))
            .child(stepper_hint("ds-blow", "Дыхание: сжатие", format!("{:.2}", d.breath_low), pal,
                |s| s.dot_sphere.breath_low = (((s.dot_sphere.breath_low - 0.02).max(0.01)) * 100.0).round() / 100.0,
                |s| s.dot_sphere.breath_low = (((s.dot_sphere.breath_low + 0.02).max(0.01)) * 100.0).round() / 100.0,
                "Минимальный радиус при выдохе (шаг 0.02)."))
            .child(stepper_hint("ds-tin", "Вдох, сек", format!("{:.2}", d.t_inhale), pal,
                |s| s.dot_sphere.t_inhale = (s.dot_sphere.t_inhale - 0.1).max(0.05),
                |s| s.dot_sphere.t_inhale = (s.dot_sphere.t_inhale + 0.1).max(0.05),
                "Длительность раздутия."))
            .child(stepper_hint("ds-tex", "Выдох, сек", format!("{:.2}", d.t_exhale), pal,
                |s| s.dot_sphere.t_exhale = (s.dot_sphere.t_exhale - 0.1).max(0.05),
                |s| s.dot_sphere.t_exhale = (s.dot_sphere.t_exhale + 0.1).max(0.05),
                "Длительность сжатия."))
            .child(stepper_hint("ds-tret", "Возврат, сек", format!("{:.2}", d.t_return), pal,
                |s| s.dot_sphere.t_return = (s.dot_sphere.t_return - 0.1).max(0.05),
                |s| s.dot_sphere.t_return = (s.dot_sphere.t_return + 0.1).max(0.05),
                "Длительность возврата к исходному радиусу."))
            .child(stepper_hint("ds-delay", "Разброс дыхания", format!("{:.2}", d.breath_delay), pal,
                |s| s.dot_sphere.breath_delay = (s.dot_sphere.breath_delay - 0.05).max(0.0),
                |s| s.dot_sphere.breath_delay = (s.dot_sphere.breath_delay + 0.05).max(0.0),
                "Задержка дыхания у частиц: волна идёт по сфере."))
            .child(stepper_hint("ds-hitgain", "Сила разлёта", format!("{:.2}", d.hit_gain), pal,
                |s| s.dot_sphere.hit_gain = (s.dot_sphere.hit_gain - 0.2).max(0.0),
                |s| s.dot_sphere.hit_gain = (s.dot_sphere.hit_gain + 0.2).max(0.0),
                "Насколько частицы разлетаются при громком звуке."))
            .child(stepper_hint("ds-hitflat", "Плоскость разлёта", format!("{:.2}", d.hit_flat), pal,
                |s| s.dot_sphere.hit_flat = (s.dot_sphere.hit_flat - 0.05).max(0.0),
                |s| s.dot_sphere.hit_flat = (s.dot_sphere.hit_flat + 0.05).max(0.0),
                "Насколько сфера сплющивается в плоскость при разлёте."))
            .child(stepper_hint("ds-frise", "Разлёт, сек", format!("{:.2}", d.flare_rise), pal,
                |s| s.dot_sphere.flare_rise = (s.dot_sphere.flare_rise - 0.05).max(0.02),
                |s| s.dot_sphere.flare_rise = (s.dot_sphere.flare_rise + 0.05).max(0.02),
                "Скорость разлёта."))
            .child(stepper_hint("ds-fhold", "Держать, сек", format!("{:.2}", d.flare_hold), pal,
                |s| s.dot_sphere.flare_hold = (s.dot_sphere.flare_hold - 0.05).max(0.0),
                |s| s.dot_sphere.flare_hold = (s.dot_sphere.flare_hold + 0.05).max(0.0),
                "Сколько держится разлёт."))
            .child(stepper_hint("ds-ffall", "Сборка, сек", format!("{:.2}", d.flare_fall), pal,
                |s| s.dot_sphere.flare_fall = (s.dot_sphere.flare_fall - 0.05).max(0.02),
                |s| s.dot_sphere.flare_fall = (s.dot_sphere.flare_fall + 0.05).max(0.02),
                "Скорость возврата в сферу."))
            .child(stepper_hint("ds-fdelay", "Разброс разлёта", format!("{:.2}", d.flare_delay), pal,
                |s| s.dot_sphere.flare_delay = (s.dot_sphere.flare_delay - 0.05).max(0.0),
                |s| s.dot_sphere.flare_delay = (s.dot_sphere.flare_delay + 0.05).max(0.0),
                "Задержка разлёта по частицам."))
            .child(row().w_full().gap(6.0).items_center()
                .child(spacer())
                .child(btn("ds-reset", "Сбросить", false, pal).on_press(|s: &mut State, tx: &mut Tx| {
                    s.dot_sphere = crate::vis::DotSphereParams::default();
                    s.persist_settings();
                    tx.instant();
                }))));
    }
    }

    if s.settings_tab == 1 {
    // распознавание
    body = body.child(section("Распознавание", pal));
    body = body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(text("Модель en-ru-uk").font(T_LABEL).color(pal.text))
            .child(
                text("Русский · English · Українська — встроенная, работает без интернета. Язык по умолчанию:")
                    .font(T_LABEL)
                    .color(pal.muted)
                    .wrap(),
            )
            .child(
                row()
                    .gap(6.0)
                    .child(
                        chip("lang-ru", "RU", s.lang == "ru", pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.set_lang("ru");
                            tx.instant();
                        }),
                    )
                    .child(
                        chip("lang-en", "EN", s.lang == "en", pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.set_lang("en");
                            tx.instant();
                        }),
                    )
                    .child(
                        chip("lang-uk", "UK", s.lang == "uk", pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.set_lang("uk");
                            tx.instant();
                        }),
                    ),
            )
            .child(
                row()
                    .gap(6.0)
                    .child(
                        chip("mode-local", "На устройстве", s.endpoint_mode == "local", pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_endpoint_mode("local");
                                tx.instant();
                            }),
                    )
                    .child(
                        chip("mode-remote", "Свой сервер", s.endpoint_mode == "remote", pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_endpoint_mode("remote");
                                tx.instant();
                            }),
                    ),
            ),
    );
    if s.endpoint_mode == "remote" {
        body = body.child(
            text_input(&s.endpoint_edit, type_::BODY)
                .key("endpoint")
                .label("Адрес эндпоинта распознавания")
                .single_line()
                .placeholder("http://192.168.1.10:8080/transcribe", pal.muted)
                .color(pal.text)
                .h(34.0)
                .px(8.0)
                .py(5.0)
                .radius(8.0)
                .fill(pal.surface2)
                .border(1.0, pal.border)
                .on_edit(|s: &mut State| &mut s.endpoint_edit)
                .on_submit(|s: &mut State, tx: &mut Tx| {
                    let t = s.endpoint_edit.text.clone();
                    s.set_endpoint(&t);
                    tx.instant();
                }),
        );
        body = body.child(
            text("Поддерживаются http:// и https://; если схему не указать, будет добавлен http://.")
                .font(T_LABEL)
                .color(pal.muted)
                .wrap(),
        );
    }

    // ИИ-обработка расшифровок: локальная модель llama.cpp или облачный OpenAI-совместимый API
    body = body.child(section("ИИ-обработка текста (LLM)", pal));
    let llm = &s.llm;
    body = body.child(
        col()
            .w_full()
            .gap(8.0)
            .child(text("Движок").font(T_LABEL).color(pal.text))
            .child(
                row()
                    .gap(6.0)
                    .flex_wrap()
                    .child(
                        chip("llm-local", "Локальная модель (llama.cpp)", llm.engine == "local", pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_llm_engine("local");
                                tx.instant();
                            }),
                    )
                    .child(
                        chip("llm-cloud", "Облако / свой сервер (OpenAI API)", llm.engine == "cloud", pal)
                            .on_press(|s: &mut State, tx: &mut Tx| {
                                s.set_llm_engine("cloud");
                                tx.instant();
                            }),
                    ),
            )
            .child(
                row()
                    .gap(6.0)
                    .flex_wrap()
                    .items_center()
                    .child(text("Обрабатывать сразу после расшифровки:").font(T_LABEL).color(pal.muted))
                    .child(
                        chip("llm-auto-on", "Вкл", llm.auto, pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.set_llm_auto(true);
                            tx.instant();
                        }),
                    )
                    .child(
                        chip("llm-auto-off", "Выкл", !llm.auto, pal).on_press(|s: &mut State, tx: &mut Tx| {
                            s.set_llm_auto(false);
                            tx.instant();
                        }),
                    ),
            ),
    );
    if llm.engine == "local" {
        let mut sug = row().w_full().gap(6.0).flex_wrap();
        for (label, reference) in [
            ("Qwen3-0.6B · 400 МБ", "unsloth/Qwen3-0.6B-GGUF:Qwen3-0.6B-Q4_K_M.gguf"),
            ("Qwen2.5-0.5B · 400 МБ", "bartowski/Qwen2.5-0.5B-Instruct-GGUF:Qwen2.5-0.5B-Instruct-Q4_K_M.gguf"),
            ("Gemma-3-1B · 800 МБ", "unsloth/gemma-3-1b-it-GGUF:gemma-3-1b-it-Q4_K_M.gguf"),
            ("Llama-3.2-1B · 800 МБ", "bartowski/Llama-3.2-1B-Instruct-GGUF:Llama-3.2-1B-Instruct-Q4_K_M.gguf"),
        ] {
            sug = sug.child(
                chip(format!("llm-sug-{label}"), label, false, pal).on_press(move |s: &mut State, tx: &mut Tx| {
                    s.llm_url_edit = TextEdit::new(reference.to_string());
                    tx.instant();
                }),
            );
        }
        let mut local = col()
            .w_full()
            .gap(6.0)
            .child(text("Скачать модель с Hugging Face").font(T_LABEL).color(pal.text))
            .child(sug)
            .child(
                text_input(&s.llm_url_edit, type_::BODY)
                    .key("llm-url")
                    .label("Ссылка на .gguf или owner/repo:file.gguf")
                    .single_line()
                    .placeholder("unsloth/Qwen3-0.6B-GGUF:Qwen3-0.6B-Q4_K_M.gguf", pal.muted)
                    .color(pal.text)
                    .h(34.0)
                    .px(8.0)
                    .py(5.0)
                    .radius(8.0)
                    .fill(pal.surface2)
                    .border(1.0, pal.border)
                    .on_edit(|s: &mut State| &mut s.llm_url_edit)
                    .on_submit(|s: &mut State, tx: &mut Tx| {
                        s.start_model_download();
                        tx.instant();
                    }),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .flex_wrap()
                    .items_center()
                    .child(
                        btn("llm-download", "Скачать модель", true, pal).on_press(
                            |s: &mut State, tx: &mut Tx| {
                                s.start_model_download();
                                tx.instant();
                            },
                        ),
                    )
                    .child(
                        btn("llm-pick-model", "Выбрать файл .gguf", false, pal).on_press(
                            |s: &mut State, tx: &mut Tx| {
                                s.pick_llm_model(tx);
                                tx.instant();
                            },
                        ),
                    ),
            );
        if let Some((name, frac)) = &s.llm_dl {
            local = local.child(
                text(format!(
                    "Скачивание {name}: {}%",
                    (frac * 100.0).round() as i32
                ))
                .font(T_LABEL)
                .color(pal.accent),
            );
        }
        local = local
            .child(
                text(if llm.local_model.trim().is_empty() {
                    "Модель не выбрана".to_string()
                } else {
                    format!("Модель: {}", llm.local_model)
                })
                .font(T_LABEL)
                .color(pal.muted)
                .truncate(),
            )
            .child(stepper(
                "llm-threads",
                "Потоки CPU",
                format!("{}", llm.threads),
                pal,
                |s| s.set_llm_threads(s.llm.threads.saturating_sub(1)),
                |s| s.set_llm_threads(s.llm.threads + 1),
            ))
            .child(
                text(
                    "Любая GGUF-модель (до 1 млрд параметров — быстро на CPU; Qwen3-0.6B лучше \
                     всего понимает русский). Инференс встроен в приложение (llama.cpp) — один \
                     и тот же путь на Windows и Android; модель скачивается в папку данных \
                     приложения или выбирается файлом.",
                )
                .font(T_LABEL)
                .color(pal.muted)
                .wrap(),
            );
        body = body.child(local);
    } else {
        body = body.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text_input(&s.llm_ep_edit, type_::BODY)
                        .key("llm-ep")
                        .label("Базовый URL API (…/v1)")
                        .single_line()
                        .placeholder("https://api.openai.com/v1", pal.muted)
                        .color(pal.text)
                        .h(34.0)
                        .px(8.0)
                        .py(5.0)
                        .radius(8.0)
                        .fill(pal.surface2)
                        .border(1.0, pal.border)
                        .on_edit(|s: &mut State| &mut s.llm_ep_edit)
                        .on_submit(|s: &mut State, tx: &mut Tx| {
                            s.commit_llm_edits();
                            tx.instant();
                        }),
                )
                .child(
                    text_input(&s.llm_model_edit, type_::BODY)
                        .key("llm-model")
                        .label("Модель (например gpt-4o-mini)")
                        .single_line()
                        .placeholder("gpt-4o-mini", pal.muted)
                        .color(pal.text)
                        .h(34.0)
                        .px(8.0)
                        .py(5.0)
                        .radius(8.0)
                        .fill(pal.surface2)
                        .border(1.0, pal.border)
                        .on_edit(|s: &mut State| &mut s.llm_model_edit)
                        .on_submit(|s: &mut State, tx: &mut Tx| {
                            s.commit_llm_edits();
                            tx.instant();
                        }),
                )
                .child(
                    text_input(&s.llm_key_edit, type_::BODY)
                        .key("llm-key")
                        .label("API-ключ (можно пусто для локального сервера)")
                        .single_line()
                        .placeholder("sk-…", pal.muted)
                        .color(pal.text)
                        .h(34.0)
                        .px(8.0)
                        .py(5.0)
                        .radius(8.0)
                        .fill(pal.surface2)
                        .border(1.0, pal.border)
                        .on_edit(|s: &mut State| &mut s.llm_key_edit)
                        .on_submit(|s: &mut State, tx: &mut Tx| {
                            s.commit_llm_edits();
                            tx.instant();
                        }),
                )
                .child(
                    text("Совместимо с OpenAI, OpenRouter, Groq, Ollama, LM Studio, llama-server. \
                           Ключ хранится в settings.json на этом устройстве.")
                        .font(T_LABEL)
                        .color(pal.muted)
                        .wrap(),
                ),
        );
    }

    // ИИ-действия (промпты-заготовки для карточки записи)
    body = body.child(section("ИИ-действия (промпты)", pal));
    body = body.child(
        text("Название — кнопка быстрого действия в карточке записи, промпт — что модель должна \
              сделать с расшифровкой. Результат сохраняется отдельным текстом (Markdown), оригинал \
              не меняется.")
            .font(T_LABEL)
            .color(pal.muted)
            .wrap(),
    );
    for i in 0..s.ai_actions.len() {
        let Some((ne, pe)) = s.act_edits.get(i) else {
            continue;
        };
        body = body.child(
            col()
                .key(format!("act-card-{i}"))
                .w_full()
                .gap(5.0)
                .px(10.0)
                .py(8.0)
                .radius(12.0)
                .fill(pal.surface)
                .border(1.0, pal.border)
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(
                            text_input(ne, type_::BODY)
                                .key(format!("act-name-{i}"))
                                .label("Название действия")
                                .single_line()
                                .color(pal.text)
                                .h(32.0)
                                .px(8.0)
                                .py(5.0)
                                .radius(8.0)
                                .fill(pal.surface2)
                                .border(1.0, pal.border)
                                .grow(1.0)
                                .on_edit(move |s: &mut State| &mut s.act_edits[i].0),
                        )
                        .child(
                            btn(format!("act-del-{i}"), "Удалить", false, pal)
                                .child(icon_stroke(IC_TRASH, pal.danger, 14.0))
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.delete_action(i);
                                    tx.instant();
                                }),
                        ),
                )
                .child(
                    text_input(pe, type_::BODY)
                        .key(format!("act-prompt-{i}"))
                        .label("Промпт")
                        .color(pal.text)
                        .h(86.0)
                        .px(8.0)
                        .py(6.0)
                        .radius(8.0)
                        .fill(pal.surface2)
                        .border(1.0, pal.border)
                        .on_edit(move |s: &mut State| &mut s.act_edits[i].1),
                ),
        );
    }
    body = body.child(
        row()
            .w_full()
            .gap(6.0)
            .flex_wrap()
            .child(
                btn("act-add", "Добавить действие", true, pal).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        s.add_action();
                        tx.instant();
                    },
                ),
            )
            .child(
                btn("act-reset", "Сбросить к стандартным", false, pal).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        s.reset_actions();
                        tx.instant();
                    },
                ),
            ),
    );

    }

    col()
        .key("page-settings")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .pb(12.0)
        .child(body)
}

// ---------------------------------------------------------------------------
// Корневой view
// ---------------------------------------------------------------------------

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let pal = palette_for(&s.theme, s.custom_bg, s.custom_accent);
    let [top, _right, bottom, _left] = cx.safe_area();
    let bottom = bottom.max(cx.keyboard_inset());

    // «Длинный режим»: на широком окне «Общее» слева, «Записи»/«Настройки» — справа.
    let (win_w, _win_h) = cx.window_size();
    let split = s.wide && win_w >= 700.0 && !cfg!(target_os = "android");

    let mut root = col().key("root").w_full().h_full().fill(pal.bg);
    if s.vis_mode != VisMode::None {
        root = root.child(
            el()
                .key("vis-bg")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels(&s.pixels),
        );
    }

    if split {
        let right_tab = if s.tab == 2 { 2 } else { 1 };
        let left = col()
            .key("pane-home")
            .grow(0.5)
            .min_w(0.0)
            .h_full()
            .px(18.0)
            .pt(8.0 + top)
            .pb(6.0 + bottom)
            .gap(10.0)
            .child(header(s, pal, false))
            .child(projects_row(s, pal))
            .child(home_page(s, pal));
        let right_body: El = if right_tab == 2 {
            settings_page(s, pal)
        } else {
            records_page(s, pal)
        };
        let tabs = row()
            .key("tabs-right")
            .gap(2.0)
            .padding(3.0)
            .radius(13.0)
            .fill(pal.surface.alpha(0.85))
            .border(1.0, pal.border)
            .child(tab_btn(1, "Записи", IC_CLOCK, right_tab == 1, pal))
            .child(tab_btn(2, "Настройки", IC_GEAR, right_tab == 2, pal));
        let right = col()
            .key("pane-right")
            .grow(0.5)
            .min_w(0.0)
            .h_full()
            .px(18.0)
            .pt(8.0 + top)
            .pb(6.0 + bottom)
            .gap(10.0)
            .child(row().w_full().items_center().justify_center().child(tabs))
            .child(right_body);
        let divider = el()
            .key("pane-divider")
            .w(1.0)
            .h_full()
            .fill(pal.border);
        root = root.child(
            row()
                .key("split")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(left)
                .child(divider)
                .child(right),
        );
    } else {
        let tab_content: El = match s.tab {
            0 => home_page(s, pal),
            1 => records_page(s, pal),
            _ => settings_page(s, pal),
        };
        let show_tabs = !cfg!(target_os = "android");
        let content = col()
            .key("content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(18.0)
            .pt(8.0 + top)
            .pb(6.0 + bottom)
            .gap(10.0)
            .child(header(s, pal, show_tabs))
            .child(projects_row(s, pal))
            .child(tab_content);
        root = root.child(content);
        #[cfg(target_os = "android")]
        {
            root = root.child(tab_bar(s, pal));
        }
    }

    // шторка деталей
    if let Some(id) = s.selected.as_deref() {
        if let Some(item) = s.items.iter().find(|i| i.id == id) {
            root = root.child(detail_sheet(s, item, pal));
        }
    }
    // тост (если есть open_id — нажатие открывает карточку записи)
    if let Some(t) = &s.toast {
        let mut card = el()
            .px(14.0)
            .py(8.0)
            .radius(999.0)
            .border(1.0, if t.open_id.is_some() { pal.accent.alpha(0.55) } else { pal.border })
            .child(text(t.text.clone()).font(T_LABEL).color(pal.text));
        if let Some(id) = t.open_id.clone() {
            card = card
                .role("button")
                .label(format!("{} — открыть запись", t.text))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.toast = None;
                    s.open_detail(&id);
                    tx.instant();
                });
        }
        root = root.child(
            row()
                .key("toast-layer")
                .pin(Some(0.0), None, Some(74.0), Some(0.0))
                .items_center()
                .justify_center()
                .child(frost(card, s.blur, pal.surface2.alpha(0.85))),
        );
    }
    // оверлей drag&drop
    if s.drop_hover {
        root = root.child(
            el()
                .key("drop-overlay")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(Color::BLACK.alpha(0.55))
                .center()
                .child(
                    el()
                        .px(20.0)
                        .py(14.0)
                        .radius(16.0)
                        .fill(pal.surface)
                        .border(1.0, pal.accent)
                        .child(text("Отпустите, чтобы импортировать аудио").font(T_H2).color(pal.text)),
                ),
        );
    }

    root.on_layout_tx(|s: &mut State, [_x, _y, w, h], tx: &mut Tx| {
        if (s.width - w).abs() > 0.5 || (s.height - h).abs() > 0.5 {
            s.width = w;
            s.height = h;
            // размер окна влияет на раскладку (длинный режим, размер буфера визуализации) —
            // перестроить кадр
            tx.instant();
        }
    })
    .on_drop_files(|s: &mut State, files: &[PathBuf], tx: &mut Tx| {
        s.import_paths(files, tx);
    })
    .on_drop_hover(|s: &mut State, over: bool, _tx: &mut Tx| {
        s.drop_hover = over;
    })
    .accepts_drag(|_s: &State, files: &[PathBuf]| files.iter().any(|p| audio::is_audio_path(p)))
}

// ---------------------------------------------------------------------------
// Мини-рендер Markdown (для ИИ-итога в карточке записи)
// ---------------------------------------------------------------------------

fn md_inline(s: &str) -> String {
    s.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .replace("~~", "")
}

const IC_CHECK: &str = "M5 12.5l4.5 4.5L19 7";

/// Отрисовать Markdown в элементы интерфейса: заголовки, списки, чекбоксы, код, абзацы.
pub fn md_view(md: &str, pal: Pal, toggle: Option<(&str, usize)>) -> El {
    let mut c = col().w_full().gap(5.0);
    let mut in_code = false;
    for (li, raw) in md.lines().enumerate() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            c = c.child(
                el()
                    .w_full()
                    .px(8.0)
                    .py(4.0)
                    .radius(6.0)
                    .fill(pal.surface2)
                    .child(text(line.to_string()).font(T_MONO).color(pal.text).wrap()),
            );
            continue;
        }
        if t.is_empty() {
            c = c.child(el().h(4.0));
            continue;
        }
        if let Some(h) = t.strip_prefix("### ") {
            c = c.child(text(md_inline(h)).font(T_H2).color(pal.text).wrap());
        } else if let Some(h) = t.strip_prefix("## ") {
            c = c.child(text(md_inline(h)).font(T_H1).color(pal.text).wrap());
        } else if let Some(h) = t.strip_prefix("# ") {
            c = c.child(text(md_inline(h)).font(T_H1).color(pal.text).wrap());
        } else if let Some(rest) = t.strip_prefix("- [ ] ").or_else(|| t.strip_prefix("* [ ] ")) {
            let mut r = row()
                .key(format!("md-task-{li}"))
                .w_full()
                .gap(8.0)
                .items_start()
                .child(
                    el()
                        .size(16.0, 16.0)
                        .radius(4.0)
                        .border(1.5, pal.muted)
                        .fill(Color::TRANSPARENT),
                )
                .child(text(md_inline(rest)).font(T_BODY).color(pal.text).wrap().grow(1.0));
            if let Some((id, ridx)) = toggle {
                let id = id.to_string();
                r = r
                    .role("checkbox")
                    .label(md_inline(rest))
                    .checked(false)
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.toggle_ai_checkbox(&id, ridx, li);
                        tx.instant();
                    });
            }
            c = c.child(r);
        } else if let Some(rest) = t
            .strip_prefix("- [x] ")
            .or_else(|| t.strip_prefix("- [X] "))
            .or_else(|| t.strip_prefix("* [x] "))
        {
            let mut r = row()
                .key(format!("md-task-{li}"))
                .w_full()
                .gap(8.0)
                .items_start()
                .child(
                    el()
                        .size(16.0, 16.0)
                        .radius(4.0)
                        .fill(pal.accent)
                        .center()
                        .child(icon_stroke(IC_CHECK, Color::WHITE, 12.0)),
                )
                .child(text(md_inline(rest)).font(T_BODY).color(pal.text).wrap().grow(1.0));
            if let Some((id, ridx)) = toggle {
                let id = id.to_string();
                r = r
                    .role("checkbox")
                    .label(md_inline(rest))
                    .checked(true)
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.toggle_ai_checkbox(&id, ridx, li);
                        tx.instant();
                    });
            }
            c = c.child(r);
        } else if let Some(rest) = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| t.strip_prefix("• "))
        {
            c = c.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_start()
                    .child(
                        el()
                            .w(16.0)
                            .h(22.0)
                            .center()
                            .child(disc(pal.accent, 6.0)),
                    )
                    .child(text(md_inline(rest)).font(T_BODY).color(pal.text).wrap().grow(1.0)),
            );
        } else if t.starts_with("---") || t.starts_with("***") {
            c = c.child(el().w_full().h(1.0).fill(pal.border));
        } else if t.starts_with('>') {
            let q = t.trim_start_matches('>').trim();
            c = c.child(
                row()
                    .w_full()
                    .child(el().w(2.0).h(18.0).radius(1.0).fill(pal.accent))
                    .child(text(md_inline(q)).font(T_BODY).color(pal.muted).wrap().grow(1.0)),
            );
        } else {
            c = c.child(text(md_inline(t)).font(T_BODY).color(pal.text).wrap());
        }
    }
    c
}
