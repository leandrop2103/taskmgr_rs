//! Internationalization (i18n) and Localization (l10n) engine for TaskMgr Rs.
//!
//! Supported languages:
//! - Portuguese (Brazil) — `PtBr` (native source language)
//! - English (United States) — `EnUs` (global default for all other countries)
//! - Spanish — `EsEs`
//!
//! Automatic detection uses the Windows user geographic location (`GetUserGeoID` + `GetGeoInfoW` ISO2)
//! with fallback to `GetUserDefaultLocaleName`:
//! - Portuguese-speaking countries -> Portuguese (Brazil)
//! - Spanish-speaking countries -> Spanish
//! - Any other country -> English (US)

mod en_us;
mod es_es;

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

const GEOCLASS_NATION: u32 = 16;
const GEO_ISO2: u32 = 4;

unsafe extern "system" {
    fn GetUserGeoID(geo_class: u32) -> i32;
    fn GetGeoInfoW(location: i32, geo_type: u32, lp_geo_data: *mut u16, cch_data: i32, lang_id: u16) -> i32;
    fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Lang {
    PtBr = 0,
    EnUs = 1,
    EsEs = 2,
}

impl Lang {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Lang::PtBr,
            2 => Lang::EsEs,
            _ => Lang::EnUs,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::PtBr => "pt-BR",
            Lang::EnUs => "en-US",
            Lang::EsEs => "es-ES",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Lang::PtBr => "Português (Brasil)",
            Lang::EnUs => "English (US)",
            Lang::EsEs => "Español",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LangPref {
    #[default]
    Auto,
    PtBr,
    EnUs,
    EsEs,
}

impl LangPref {
    pub fn as_str(self) -> &'static str {
        match self {
            LangPref::Auto => "auto",
            LangPref::PtBr => "pt-BR",
            LangPref::EnUs => "en-US",
            LangPref::EsEs => "es-ES",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "pt" | "pt-br" | "pt_br" => LangPref::PtBr,
            "en" | "en-us" | "en_us" => LangPref::EnUs,
            "es" | "es-es" | "es_es" => LangPref::EsEs,
            _ => LangPref::Auto,
        }
    }
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(Lang::EnUs as u8);
static DETECTED_INFO: OnceLock<(Option<String>, Option<String>, Lang)> = OnceLock::new();

const PORTUGUESE_COUNTRIES: &[&str] = &["BR", "PT", "AO", "MZ", "CV", "GW", "ST", "TL", "MO"];
const SPANISH_COUNTRIES: &[&str] = &[
    "ES", "MX", "AR", "CO", "CL", "PE", "VE", "EC", "GT", "CU", "BO", "DO", "HN", "PY", "SV",
    "NI", "CR", "PA", "UY", "PR", "GQ",
];

/// Resolves the UI language from an ISO 3166-1 alpha-2 country code (primary) and
/// BCP-47 locale name (fallback if country is unavailable).
pub fn resolve_lang_from_location(country_iso2: Option<&str>, locale_name: Option<&str>) -> Lang {
    if let Some(code) = country_iso2 {
        let up = code.trim().to_ascii_uppercase();
        if up.len() == 2 && up.bytes().all(|b| b.is_ascii_alphabetic()) {
            if PORTUGUESE_COUNTRIES.contains(&up.as_str()) {
                return Lang::PtBr;
            }
            if SPANISH_COUNTRIES.contains(&up.as_str()) {
                return Lang::EsEs;
            }
            return Lang::EnUs;
        }
    }

    if let Some(loc) = locale_name {
        let low = loc.trim().to_ascii_lowercase();
        if low == "pt" || low.starts_with("pt-") || low.starts_with("pt_") {
            return Lang::PtBr;
        }
        if low == "es" || low.starts_with("es-") || low.starts_with("es_") {
            return Lang::EsEs;
        }
    }

    Lang::EnUs
}

fn query_windows_geo_iso2() -> Option<String> {
    unsafe {
        let geo_id = GetUserGeoID(GEOCLASS_NATION);
        if geo_id == -1 {
            return None;
        }
        let mut buf = [0u16; 16];
        let len = GetGeoInfoW(geo_id, GEO_ISO2, buf.as_mut_ptr(), buf.len() as i32, 0);
        if len > 1 {
            let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn query_windows_locale_name() -> Option<String> {
    unsafe {
        let mut buf = [0u16; 85];
        let len = GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32);
        if len > 1 {
            let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn detected_info() -> &'static (Option<String>, Option<String>, Lang) {
    DETECTED_INFO.get_or_init(|| {
        let iso2 = query_windows_geo_iso2();
        let locale = query_windows_locale_name();
        let lang = resolve_lang_from_location(iso2.as_deref(), locale.as_deref());
        (iso2, locale, lang)
    })
}

pub fn detected_system_lang() -> Lang {
    detected_info().2
}

pub fn detected_country_code() -> Option<&'static str> {
    detected_info().0.as_deref()
}

pub fn detected_locale_name() -> Option<&'static str> {
    detected_info().1.as_deref()
}

fn lang_config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let dir = base.join("TaskMgrRs");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("language.cfg")
}

pub fn load_lang_pref() -> LangPref {
    let path = lang_config_path();
    match std::fs::read_to_string(path) {
        Ok(content) => LangPref::parse(&content),
        Err(_) => LangPref::Auto,
    }
}

pub fn save_lang_pref(pref: LangPref) {
    let path = lang_config_path();
    let _ = std::fs::write(path, pref.as_str());
}

/// Initializes the active language from saved user preference or automatic system location.
pub fn init() -> LangPref {
    let pref = load_lang_pref();
    apply_pref(pref, false);
    pref
}

pub fn apply_pref(pref: LangPref, persist: bool) {
    let lang = match pref {
        LangPref::Auto => detected_system_lang(),
        LangPref::PtBr => Lang::PtBr,
        LangPref::EnUs => Lang::EnUs,
        LangPref::EsEs => Lang::EsEs,
    };
    ACTIVE_LANG.store(lang as u8, Ordering::Release);
    if persist {
        save_lang_pref(pref);
    }
}

#[inline]
pub fn current_lang() -> Lang {
    Lang::from_u8(ACTIVE_LANG.load(Ordering::Acquire))
}

/// Translates a static Portuguese (Brazil) UI string into the currently active language.
/// Zero heap allocations; O(1) lookup compiled into static match tables.
#[inline]
pub fn t(pt_br: &'static str) -> &'static str {
    match current_lang() {
        Lang::PtBr => pt_br,
        Lang::EnUs => en_us::translate(pt_br).unwrap_or(pt_br),
        Lang::EsEs => es_es::translate(pt_br).unwrap_or(pt_br),
    }
}

/// Translates a dynamic string slice when a matching catalog entry exists, otherwise returns it as-is.
pub fn t_dyn(pt_br: &str) -> Cow<'_, str> {
    match current_lang() {
        Lang::PtBr => Cow::Borrowed(pt_br),
        Lang::EnUs => match en_us::translate(pt_br) {
            Some(s) => Cow::Borrowed(s),
            None => Cow::Borrowed(pt_br),
        },
        Lang::EsEs => match es_es::translate(pt_br) {
            Some(s) => Cow::Borrowed(s),
            None => Cow::Borrowed(pt_br),
        },
    }
}

/// Selects directly between Portuguese (BR), English (US), and Spanish variants.
#[inline]
pub fn tr3<'a>(pt_br: &'a str, en_us: &'a str, es_es: &'a str) -> &'a str {
    match current_lang() {
        Lang::PtBr => pt_br,
        Lang::EnUs => en_us,
        Lang::EsEs => es_es,
    }
}

// ============================================================================
// LOCALIZATION (l10n): numbers, decimals, percentages, and dates
// ============================================================================

/// Formats an integer with the specified language's thousands separator.
pub fn fmt_thousands_for(num: u64, lang: Lang) -> String {
    let sep = match lang {
        Lang::EnUs => ',',
        Lang::PtBr | Lang::EsEs => '.',
    };
    let s = num.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let rem = s.len() % 3;
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (i == rem || (i > rem && (i - rem).is_multiple_of(3))) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// Formats an integer with locale-appropriate thousands separators.
pub fn fmt_thousands(num: u64) -> String {
    fmt_thousands_for(num, current_lang())
}

/// Formats a floating-point number with `decimals` fractional digits for a specific language.
pub fn fmt_decimal_for(val: f64, decimals: usize, lang: Lang) -> String {
    let s = format!("{val:.decimals$}");
    if matches!(lang, Lang::PtBr | Lang::EsEs) {
        s.replace('.', ",")
    } else {
        s
    }
}

/// Formats a floating-point number with `decimals` fractional digits using the localized decimal separator.
pub fn fmt_decimal(val: f64, decimals: usize) -> String {
    fmt_decimal_for(val, decimals, current_lang())
}

/// Formats a percentage value with 1 decimal place and localized decimal separator (e.g. `12,3%` or `12.3%`).
pub fn fmt_pct_1(val: f32) -> String {
    format!("{}%", fmt_decimal(val as f64, 1))
}

/// Short weekday name (`0 = Sunday .. 6 = Saturday`) for a given language.
pub fn day_short_for(day_of_week: u16, lang: Lang) -> &'static str {
    let idx = (day_of_week as usize).min(6);
    match lang {
        Lang::PtBr => ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"][idx],
        Lang::EnUs => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][idx],
        Lang::EsEs => ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"][idx],
    }
}

/// Short weekday name (`0 = Sunday .. 6 = Saturday`).
pub fn day_short(day_of_week: u16) -> &'static str {
    day_short_for(day_of_week, current_lang())
}

/// Short month name (`1 = Jan .. 12 = Dec`) for a given language.
pub fn month_short_for(month: u16, lang: Lang) -> &'static str {
    let idx = (month as usize).min(12);
    match lang {
        Lang::PtBr => [
            "", "Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov", "Dez",
        ][idx],
        Lang::EnUs => [
            "", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][idx],
        Lang::EsEs => [
            "", "Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov", "Dic",
        ][idx],
    }
}

/// Short month name (`1 = Jan .. 12 = Dec`).
pub fn month_short(month: u16) -> &'static str {
    month_short_for(month, current_lang())
}

/// Formats a local date/time for a given language (`DD/MM/YYYY` for PT-BR/ES, `MM/DD/YYYY` for EN-US).
pub fn fmt_date_time_for(day: u16, month: u16, year: u16, hour: u16, min: u16, sec: u16, lang: Lang) -> String {
    match lang {
        Lang::EnUs => format!("{month:02}/{day:02}/{year:04} {hour:02}:{min:02}:{sec:02}"),
        Lang::PtBr | Lang::EsEs => format!("{day:02}/{month:02}/{year:04} {hour:02}:{min:02}:{sec:02}"),
    }
}

/// Formats a local date/time according to the active locale (`DD/MM/YYYY` for PT-BR/ES, `MM/DD/YYYY` for EN-US).
pub fn fmt_date_time(day: u16, month: u16, year: u16, hour: u16, min: u16, sec: u16) -> String {
    fmt_date_time_for(day, month, year, hour, min, sec, current_lang())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_lang_from_location_countries() {
        assert_eq!(resolve_lang_from_location(Some("BR"), Some("en-US")), Lang::PtBr);
        assert_eq!(resolve_lang_from_location(Some("PT"), Some("en-GB")), Lang::PtBr);
        assert_eq!(resolve_lang_from_location(Some("AO"), None), Lang::PtBr);

        assert_eq!(resolve_lang_from_location(Some("ES"), Some("en-US")), Lang::EsEs);
        assert_eq!(resolve_lang_from_location(Some("MX"), None), Lang::EsEs);
        assert_eq!(resolve_lang_from_location(Some("AR"), None), Lang::EsEs);
        assert_eq!(resolve_lang_from_location(Some("CO"), None), Lang::EsEs);

        assert_eq!(resolve_lang_from_location(Some("US"), Some("pt-BR")), Lang::EnUs);
        assert_eq!(resolve_lang_from_location(Some("DE"), Some("de-DE")), Lang::EnUs);
        assert_eq!(resolve_lang_from_location(Some("JP"), Some("ja-JP")), Lang::EnUs);
        assert_eq!(resolve_lang_from_location(Some("FR"), None), Lang::EnUs);
    }

    #[test]
    fn test_resolve_lang_from_location_fallback_locale() {
        assert_eq!(resolve_lang_from_location(None, Some("pt-BR")), Lang::PtBr);
        assert_eq!(resolve_lang_from_location(None, Some("es-MX")), Lang::EsEs);
        assert_eq!(resolve_lang_from_location(None, Some("fr-FR")), Lang::EnUs);
        assert_eq!(resolve_lang_from_location(None, None), Lang::EnUs);
    }

    #[test]
    fn test_lang_pref_parse() {
        assert_eq!(LangPref::parse("auto"), LangPref::Auto);
        assert_eq!(LangPref::parse("pt-BR"), LangPref::PtBr);
        assert_eq!(LangPref::parse("en-US"), LangPref::EnUs);
        assert_eq!(LangPref::parse("es-ES"), LangPref::EsEs);
        assert_eq!(LangPref::parse("unknown"), LangPref::Auto);
    }

    #[test]
    fn test_translations_and_l10n() {
        // Test core keys exist in both English and Spanish catalogs
        let core_keys = [
            "Gerenciador de Tarefas",
            "Processos",
            "Desempenho",
            "Memória (ResMon)",
            "Disco (ResMon)",
            "Rede (ResMon)",
            "Configurações",
            "Finalizar tarefa",
            "Executar nova tarefa",
        ];
        for key in core_keys {
            assert!(
                en_us::translate(key).is_some(),
                "Missing EN-US translation for '{key}'"
            );
            assert!(
                es_es::translate(key).is_some(),
                "Missing ES-ES translation for '{key}'"
            );
        }

        assert_eq!(fmt_thousands_for(1_234_567, Lang::EnUs), "1,234,567");
        assert_eq!(fmt_decimal_for(12.5, 1, Lang::EnUs), "12.5");
        assert_eq!(fmt_date_time_for(25, 11, 2026, 8, 30, 5, Lang::EnUs), "11/25/2026 08:30:05");

        assert_eq!(fmt_thousands_for(1_234_567, Lang::PtBr), "1.234.567");
        assert_eq!(fmt_decimal_for(12.5, 1, Lang::PtBr), "12,5");
        assert_eq!(fmt_date_time_for(25, 11, 2026, 8, 30, 5, Lang::PtBr), "25/11/2026 08:30:05");

        assert_eq!(fmt_thousands_for(1_234_567, Lang::EsEs), "1.234.567");
        assert_eq!(fmt_decimal_for(12.5, 1, Lang::EsEs), "12,5");
        assert_eq!(day_short_for(1, Lang::EsEs), "Lun");
        assert_eq!(month_short_for(1, Lang::EsEs), "Ene");
    }
}
