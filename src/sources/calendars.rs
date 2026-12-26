use crate::config::LocationConfig;
use crate::sources::{SourceResult, TickerItem};
use chrono::{Datelike, Local, NaiveDate, Timelike, Utc, Weekday};

/// Despacha el cálculo de ciclos calendáricos tradicionales (100% offline).
pub fn compute(
    custom_name: &str,
    tradition: &str,
    location: Option<&LocationConfig>,
    langs: &[String],
) -> SourceResult {
    let now_local = Local::now();
    let date = now_local.date_naive();
    let now_mins = (now_local.hour() * 60 + now_local.minute()) as f64;
    let offset_mins = now_local.offset().local_minus_utc() as f64 / 60.0;

    match tradition.trim().to_lowercase().as_str() {
        "hebrew" | "hebreo" => compute_hebrew(custom_name, date, langs),
        "islamic" | "islamico" | "hijri" => {
            compute_islamic(custom_name, date, now_mins, offset_mins, location, langs)
        }
        "tonalpohualli" | "mexica" | "nahua" | "azteca" => {
            compute_tonalpohualli(custom_name, date, langs)
        }
        other => SourceResult {
            items: vec![TickerItem {
                title: format!("Tradición calendárica desconocida: {other}"),
                url: None,
                source_name: "Calendario".to_string(),
            }],
            accent_color: None,
        },
    }
}

/// Julian Day Number (JDN) exacto para una fecha gregoriana civil (Fliegel–Van Flandern).
pub fn gregorian_to_jdn(date: NaiveDate) -> i64 {
    let y = date.year() as i64;
    let m = date.month() as i64;
    let d = date.day() as i64;
    let a = (14 - m) / 12;
    let y2 = y + 4800 - a;
    let m2 = m + 12 * a - 3;
    d + (153 * m2 + 2) / 5 + 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 - 32045
}

// ============================================================================
// 1. CALENDARIO HEBREO (Algoritmo de Gauss / Dershowitz & Reingold)
// ============================================================================

const HEBREW_EPOCH_RD: i64 = -1_373_428;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HebrewDate {
    pub year: i64,
    /// Mes en orden bíblico (1=Nisán .. 6=Elul, 7=Tishrei .. 11=Shevat, 12=Adar/Adar I, 13=Adar II)
    pub month: u8,
    pub day: u8,
    pub is_leap: bool,
}

fn is_hebrew_leap(year: i64) -> bool {
    (7 * year + 1).rem_euclid(19) < 7
}

fn hebrew_elapsed_days(year: i64) -> i64 {
    let months_elapsed = (235 * year - 234).div_euclid(19);
    let parts_elapsed = 204 + 793 * months_elapsed.rem_euclid(1080);
    let hours_elapsed = 5 + 12 * months_elapsed + 793 * months_elapsed.div_euclid(1080)
        + parts_elapsed.div_euclid(1080);
    let conjunction_day = 1 + 29 * months_elapsed + hours_elapsed.div_euclid(24);
    let conjunction_parts = 1080 * hours_elapsed.rem_euclid(24) + parts_elapsed.rem_euclid(1080);

    let alt_day = if conjunction_parts >= 19440
        || (conjunction_day.rem_euclid(7) == 2
            && conjunction_parts >= 9924
            && !is_hebrew_leap(year))
        || (conjunction_day.rem_euclid(7) == 1
            && conjunction_parts >= 16789
            && is_hebrew_leap(year - 1))
    {
        conjunction_day + 1
    } else {
        conjunction_day
    };

    if matches!(alt_day.rem_euclid(7), 0 | 3 | 5) {
        alt_day + 1
    } else {
        alt_day
    }
}

fn hebrew_new_year_rd(year: i64) -> i64 {
    HEBREW_EPOCH_RD + hebrew_elapsed_days(year)
}

fn hebrew_year_days(year: i64) -> i64 {
    hebrew_new_year_rd(year + 1) - hebrew_new_year_rd(year)
}

fn hebrew_month_days(year: i64, month: u8) -> u8 {
    let ydays = hebrew_year_days(year);
    match month {
        1 | 3 | 5 | 7 | 11 => 30,
        2 | 4 | 6 | 10 | 13 => 29,
        8 => {
            // Jeshván: 30 solo en año completo (355 o 385 días)
            if ydays % 10 == 5 { 30 } else { 29 }
        }
        9 => {
            // Kislev: 29 solo en año deficiente (353 o 383 días)
            if ydays % 10 == 3 { 29 } else { 30 }
        }
        12 => {
            if is_hebrew_leap(year) { 30 } else { 29 }
        }
        _ => 29,
    }
}

/// Orden civil de los meses desde 1 Tishrei hasta 29 Elul.
fn hebrew_civil_months(is_leap: bool) -> &'static [u8] {
    if is_leap {
        &[7, 8, 9, 10, 11, 12, 13, 1, 2, 3, 4, 5, 6]
    } else {
        &[7, 8, 9, 10, 11, 12, 1, 2, 3, 4, 5, 6]
    }
}

pub fn hebrew_to_rd(year: i64, month: u8, day: u8) -> i64 {
    let mut rd = hebrew_new_year_rd(year);
    for &m in hebrew_civil_months(is_hebrew_leap(year)) {
        if m == month {
            break;
        }
        rd += hebrew_month_days(year, m) as i64;
    }
    rd + (day as i64 - 1)
}

pub fn gregorian_to_hebrew(date: NaiveDate) -> HebrewDate {
    let rd = gregorian_to_jdn(date) - 1_721_425;
    let mut year = ((rd - HEBREW_EPOCH_RD) as f64 / 365.2468).floor() as i64 + 1;
    while hebrew_new_year_rd(year + 1) <= rd {
        year += 1;
    }
    while hebrew_new_year_rd(year) > rd {
        year -= 1;
    }

    let is_leap = is_hebrew_leap(year);
    let mut rem = rd - hebrew_new_year_rd(year);
    for &m in hebrew_civil_months(is_leap) {
        let md = hebrew_month_days(year, m) as i64;
        if rem < md {
            return HebrewDate {
                year,
                month: m,
                day: (rem + 1) as u8,
                is_leap,
            };
        }
        rem -= md;
    }

    HebrewDate {
        year,
        month: 6,
        day: 29,
        is_leap,
    }
}

fn hebrew_month_name(month: u8, is_leap: bool) -> (&'static str, &'static str) {
    match month {
        1 => ("Nisán", "ניסן"),
        2 => ("Iyar", "אייר"),
        3 => ("Siván", "סיוון"),
        4 => ("Tamuz", "תמוז"),
        5 => ("Av", "אב"),
        6 => ("Elul", "אלול"),
        7 => ("Tishrei", "תשרי"),
        8 => ("Jeshván", "חשוון"),
        9 => ("Kislev", "כסלו"),
        10 => ("Tevet", "טבת"),
        11 => ("Shevat", "שבט"),
        12 => {
            if is_leap {
                ("Adar I", "אדר א׳")
            } else {
                ("Adar", "אדר")
            }
        }
        13 => ("Adar II", "אדר ב׳"),
        _ => ("Tishrei", "תשרי"),
    }
}

fn hebrew_weekday_name(wd: Weekday) -> (&'static str, &'static str) {
    match wd {
        Weekday::Sun => ("Yom Rishón (1.º)", "יום ראשון"),
        Weekday::Mon => ("Yom Shení (2.º)", "יום שני"),
        Weekday::Tue => ("Yom Shlishí (3.º)", "יום שלישי"),
        Weekday::Wed => ("Yom Revií (4.º)", "יום רביעי"),
        Weekday::Thu => ("Yom Jamishí (5.º)", "יום חמישי"),
        Weekday::Fri => ("Yom Shishí (6.º · víspera de Shabat)", "יום שישי"),
        Weekday::Sat => ("Shabat Shalom", "שבת שלום"),
    }
}

fn hebrew_holiday_today(h: HebrewDate) -> Option<String> {
    let purim_month = if h.is_leap { 13 } else { 12 };
    match (h.month, h.day) {
        (7, 1) | (7, 2) => Some("Rosh Hashaná (Año Nuevo Judío)".into()),
        (7, 10) => Some("Yom Kipur (Día de la Expiación)".into()),
        (7, 15..=21) => Some(format!("Sucot (día {}/7)", h.day - 14)),
        (7, 22) => Some("Sheminí Atzeret / Simjat Torá".into()),
        (9, 25..=30) => Some(format!("Jánuca (día {}/8)", h.day - 24)),
        (10, 1..=3) => {
            let kislev_len = hebrew_month_days(h.year, 9);
            let chanukah_day = (kislev_len - 24) + h.day;
            if chanukah_day <= 8 {
                Some(format!("Jánuca (día {chanukah_day}/8)"))
            } else {
                None
            }
        }
        (10, 10) => Some("Asará BeTevet (Ayuno del 10 de Tevet)".into()),
        (11, 15) => Some("Tu BiShvat (Año Nuevo de los Árboles)".into()),
        (m, 14) if m == purim_month => Some("Purim (Fiesta de las Suertes)".into()),
        (1, 15..=21) => Some(format!("Pésaj / Pascua (día {}/7)", h.day - 14)),
        (2, 18) => Some("Lag BaÓmer (día 33 de la Cuenta del Ómer)".into()),
        (3, 6) => Some("Shavuot (Fiesta de las Semanas)".into()),
        (5, 9) => Some("Tishá BeAv".into()),
        (_, 1) => Some(format!(
            "Rosh Jódesh {} (Luna nueva del mes)",
            hebrew_month_name(h.month, h.is_leap).0
        )),
        _ => None,
    }
}

fn next_hebrew_feast(today_rd: i64, h: HebrewDate) -> (&'static str, i64) {
    let mut candidates: Vec<(&'static str, i64)> = Vec::new();
    for y in [h.year, h.year + 1] {
        let leap = is_hebrew_leap(y);
        let purim_m = if leap { 13 } else { 12 };
        candidates.push(("Rosh Hashaná", hebrew_to_rd(y, 7, 1)));
        candidates.push(("Yom Kipur", hebrew_to_rd(y, 7, 10)));
        candidates.push(("Sucot", hebrew_to_rd(y, 7, 15)));
        candidates.push(("Jánuca", hebrew_to_rd(y, 9, 25)));
        candidates.push(("Tu BiShvat", hebrew_to_rd(y, 11, 15)));
        candidates.push(("Purim", hebrew_to_rd(y, purim_m, 14)));
        candidates.push(("Pésaj", hebrew_to_rd(y, 1, 15)));
        candidates.push(("Shavuot", hebrew_to_rd(y, 3, 6)));
    }
    candidates
        .into_iter()
        .filter(|(_, rd)| *rd > today_rd)
        .min_by_key(|(_, rd)| *rd)
        .map(|(name, rd)| (name, rd - today_rd))
        .unwrap_or(("Rosh Hashaná", 1))
}

fn compute_hebrew(custom_name: &str, date: NaiveDate, langs: &[String]) -> SourceResult {
    let h = gregorian_to_hebrew(date);
    let today_rd = gregorian_to_jdn(date) - 1_721_425;
    let (m_es, m_he) = hebrew_month_name(h.month, h.is_leap);
    let (wd_es, wd_he) = hebrew_weekday_name(date.weekday());
    let metonic_year = ((h.year - 1).rem_euclid(19)) + 1;
    let year_kind = if h.is_leap { "año bisiesto (13 meses)" } else { "año común (12 meses)" };

    let show_he = langs.iter().any(|l| matches!(l.to_lowercase().as_str(), "he" | "heb" | "hebreo"));
    let show_es = langs.is_empty()
        || langs.iter().any(|l| matches!(l.to_lowercase().as_str(), "es" | "spa" | "español"));

    let badge = if custom_name.trim().is_empty() || custom_name.eq_ignore_ascii_case("hebreo") {
        "✡ Hebreo".to_string()
    } else {
        custom_name.trim().to_string()
    };

    let date_title = match (show_he, show_es) {
        (true, true) => format!(
            "{} de {} de {} · {} {} {} · {} ({})",
            h.day, m_es, h.year, h.day, m_he, h.year, wd_es, wd_he
        ),
        (true, false) => format!("{} {} {} · {}", h.day, m_he, h.year, wd_he),
        _ => format!("{} de {} de {} · {}", h.day, m_es, h.year, wd_es),
    };

    let mut items = vec![TickerItem {
        title: date_title,
        url: None,
        source_name: badge.clone(),
    }];

    // Festividad del día o Cuenta del Ómer
    if let Some(hol) = hebrew_holiday_today(h) {
        items.push(TickerItem {
            title: format!("Hoy: {hol}"),
            url: None,
            source_name: "✡ Festividad".to_string(),
        });
    }

    // Cuenta del Ómer (16 de Nisán al 5 de Siván)
    let pesach_2 = hebrew_to_rd(h.year, 1, 16);
    if today_rd >= pesach_2 && today_rd < pesach_2 + 49 {
        let omer_day = today_rd - pesach_2 + 1;
        items.push(TickerItem {
            title: format!("Cuenta del Ómer: día {omer_day} de 49"),
            url: None,
            source_name: "✡ Ómer".to_string(),
        });
    }

    // Próxima festividad + Shabat + ciclo metónico
    let (next_name, next_days) = next_hebrew_feast(today_rd, h);
    let days_to_shabbat = match date.weekday() {
        Weekday::Sat => 0,
        wd => 6 - wd.num_days_from_sunday(),
    };
    let shabbat_str = if days_to_shabbat == 0 {
        "hoy es Shabat".to_string()
    } else if days_to_shabbat == 1 {
        "Shabat comienza al atardecer".to_string()
    } else {
        format!("próximo Shabat en {days_to_shabbat} d")
    };

    items.push(TickerItem {
        title: format!(
            "Próxima festividad: {next_name} en {next_days} d · {shabbat_str} · Ciclo metónico {metonic_year}/19 ({year_kind})"
        ),
        url: None,
        source_name: "✡ Ciclo".to_string(),
    });

    SourceResult {
        items,
        accent_color: None,
    }
}

// ============================================================================
// 2. CALENDARIO ISLÁMICO / HIJRI + HORAS DE ORACIÓN (SALAT)
// ============================================================================

const ISLAMIC_EPOCH_JDN: i64 = 1_948_440;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IslamicDate {
    pub year: i64,
    pub month: u8,
    pub day: u8,
}

pub fn islamic_to_jdn(year: i64, month: u8, day: u8) -> i64 {
    let m_days = (29.5 * (month as i64 - 1) as f64).ceil() as i64;
    (day as i64) + m_days + (year - 1) * 354 + (3 + 11 * year).div_euclid(30) + ISLAMIC_EPOCH_JDN - 1
}

pub fn gregorian_to_islamic(date: NaiveDate) -> IslamicDate {
    let jdn = gregorian_to_jdn(date);
    let mut year = ((30 * (jdn - ISLAMIC_EPOCH_JDN) + 10646).div_euclid(10631)).max(1);
    while islamic_to_jdn(year + 1, 1, 1) <= jdn {
        year += 1;
    }
    while islamic_to_jdn(year, 1, 1) > jdn {
        year -= 1;
    }

    let mut month = 1u8;
    for m in 1..=12u8 {
        if islamic_to_jdn(year, m, 1) <= jdn {
            month = m;
        } else {
            break;
        }
    }
    let day = (jdn - islamic_to_jdn(year, month, 1) + 1).clamp(1, 30) as u8;

    IslamicDate { year, month, day }
}

fn islamic_month_info(month: u8) -> (&'static str, &'static str, bool) {
    match month {
        1 => ("Muharram", "محرم", true),
        2 => ("Safar", "صفر", false),
        3 => ("Rabi al-Awwal", "ربيع الأول", false),
        4 => ("Rabi al-Thani", "ربيع الثاني", false),
        5 => ("Yumada al-Ula", "جمادى الأولى", false),
        6 => ("Yumada al-Thani", "جمادى الآخرة", false),
        7 => ("Rayab", "رجب", true),
        8 => ("Shaabán", "شعبان", false),
        9 => ("Ramadán", "رمضان", false),
        10 => ("Shawwal", "شوال", false),
        11 => ("Dhul Qadah", "ذو القعدة", true),
        _ => ("Dhul Hiyyah", "ذو الحجة", true),
    }
}

fn islamic_holiday_today(h: IslamicDate) -> Option<&'static str> {
    match (h.month, h.day) {
        (1, 1) => Some("Ras as-Sana (Año Nuevo Islámico)"),
        (1, 10) => Some("Día de Ashura"),
        (3, 12) => Some("Mawlid an-Nabi"),
        (7, 27) => Some("Al-Isra wal-Mi'raj (Viaje Nocturno)"),
        (8, 15) => Some("Nisf Shaabán"),
        (9, 1) => Some("Inicio del mes bendito de Ramadán"),
        (9, 27) => Some("Laylat al-Qadr (Noche del Decreto)"),
        (10, 1) => Some("Eid al-Fitr (Fiesta del fin del ayuno)"),
        (12, 9) => Some("Día de Arafah"),
        (12, 10) => Some("Eid al-Adha (Fiesta del Sacrificio)"),
        _ => None,
    }
}

fn next_islamic_event(today_jdn: i64, h: IslamicDate) -> (&'static str, i64) {
    let mut candidates = Vec::new();
    for y in [h.year, h.year + 1] {
        candidates.push(("Año Nuevo Islámico", islamic_to_jdn(y, 1, 1)));
        candidates.push(("Ashura", islamic_to_jdn(y, 1, 10)));
        candidates.push(("Isra y Mi'raj", islamic_to_jdn(y, 7, 27)));
        candidates.push(("Ramadán", islamic_to_jdn(y, 9, 1)));
        candidates.push(("Eid al-Fitr", islamic_to_jdn(y, 10, 1)));
        candidates.push(("Eid al-Adha", islamic_to_jdn(y, 12, 10)));
    }
    candidates
        .into_iter()
        .filter(|(_, j)| *j > today_jdn)
        .min_by_key(|(_, j)| *j)
        .map(|(name, j)| (name, j - today_jdn))
        .unwrap_or(("Ramadán", 1))
}

fn compute_islamic(
    custom_name: &str,
    date: NaiveDate,
    now_mins: f64,
    offset_mins: f64,
    location: Option<&LocationConfig>,
    langs: &[String],
) -> SourceResult {
    let h = gregorian_to_islamic(date);
    let today_jdn = gregorian_to_jdn(date);
    let (m_es, m_ar, is_sacred) = islamic_month_info(h.month);

    let show_ar = langs
        .iter()
        .any(|l| matches!(l.to_lowercase().as_str(), "ar" | "ara" | "arabe" | "árabe"));
    let show_es = langs.is_empty()
        || langs
            .iter()
            .any(|l| matches!(l.to_lowercase().as_str(), "es" | "spa" | "español"));

    let badge = if custom_name.trim().is_empty() || custom_name.eq_ignore_ascii_case("islamico") {
        "☪ Hijri".to_string()
    } else {
        custom_name.trim().to_string()
    };

    let sacred_tag = if is_sacred { " · Mes sagrado" } else { "" };
    let date_title = match (show_ar, show_es) {
        (true, true) => format!(
            "{} de {} de {} H · {} {} {} هـ{sacred_tag} (cálculo tabular ±1 d)",
            h.day, m_es, h.year, h.day, m_ar, h.year
        ),
        (true, false) => format!("{} {} {} هـ", h.day, m_ar, h.year),
        _ => format!(
            "{} de {} de {} H{sacred_tag} (cálculo tabular ±1 d)",
            h.day, m_es, h.year
        ),
    };

    let mut items = vec![TickerItem {
        title: date_title,
        url: None,
        source_name: badge,
    }];

    if let Some(hol) = islamic_holiday_today(h) {
        items.push(TickerItem {
            title: format!("Hoy: {hol}"),
            url: None,
            source_name: "☪ Festividad".to_string(),
        });
    } else if h.month == 9 {
        items.push(TickerItem {
            title: format!("Mes de Ramadán · día {}/30", h.day),
            url: None,
            source_name: "☪ Ramadán".to_string(),
        });
    }

    // Horas de oración (Salat) si se definió `[location]`
    if let Some(loc) = location {
        if let Some(salat) = compute_salat_times(loc, now_mins, offset_mins) {
            items.push(TickerItem {
                title: salat,
                url: None,
                source_name: "☪ Salat".to_string(),
            });
        }
    }

    let (next_name, next_days) = next_islamic_event(today_jdn, h);
    let cycle_year = ((h.year - 1).rem_euclid(30)) + 1;
    items.push(TickerItem {
        title: format!(
            "Próximo hito: {next_name} en {next_days} d · Año lunar {cycle_year}/30 del ciclo Hijri"
        ),
        url: None,
        source_name: "☪ Ciclo".to_string(),
    });

    SourceResult {
        items,
        accent_color: None,
    }
}

/// Calcula los horarios de las 5 oraciones diarias (MWL: Fayr -18°, Isha -17°, Asr Shafi'i).
fn compute_salat_times(loc: &LocationConfig, now_mins: f64, offset_mins: f64) -> Option<String> {
    let jd = (Utc::now().timestamp_millis() as f64 / 86_400_000.0) + 2_440_587.5;
    let t = (jd - 2_451_545.0) / 36_525.0;
    let l0 = (280.46646 + 36_000.76983 * t).rem_euclid(360.0);
    let m = (357.52911 + 35_999.05029 * t).rem_euclid(360.0).to_radians();
    let c = 1.914602 * m.sin() + 0.019993 * (2.0 * m).sin();
    let sun_lon = (l0 + c).to_radians();
    let eps = (23.439291 - 0.0130042 * t).to_radians();
    let dec = (eps.sin() * sun_lon.sin()).asin();

    let y = (eps / 2.0).tan().powi(2);
    let e = 0.016_708_634;
    let l0r = l0.to_radians();
    let eot_min = (y * (2.0 * l0r).sin() - 2.0 * e * m.sin()).to_degrees() * 4.0;

    let dhuhr = 720.0 - 4.0 * loc.lon - eot_min + offset_mins;
    let lat = loc.lat.to_radians();

    let hour_angle_for_alt = |alt_deg: f64| -> Option<f64> {
        let cos_ha = (alt_deg.to_radians().sin() - lat.sin() * dec.sin()) / (lat.cos() * dec.cos());
        if cos_ha.abs() <= 1.0 {
            Some(cos_ha.acos().to_degrees() * 4.0)
        } else {
            None
        }
    };

    let fajr = dhuhr - hour_angle_for_alt(-18.0)?;
    let sunrise = dhuhr - hour_angle_for_alt(-0.833)?;
    let asr_alt = (1.0 / (1.0 + (lat - dec).abs().tan())).atan().to_degrees();
    let asr = dhuhr + hour_angle_for_alt(asr_alt)?;
    let maghrib = dhuhr + hour_angle_for_alt(-0.833)?;
    let isha = dhuhr + hour_angle_for_alt(-17.0)?;

    let prayers = [
        ("Fayr", fajr),
        ("Dhuhr", dhuhr),
        ("Asr", asr),
        ("Magrib", maghrib),
        ("Isha", isha),
    ];

    let next_str = if let Some((name, t_min)) = prayers.iter().find(|(_, t)| *t > now_mins) {
        let diff = (t_min - now_mins).round() as i32;
        format!("próxima {name} en {}h {:02}m", diff / 60, diff % 60)
    } else {
        let diff = ((fajr + 1440.0) - now_mins).round() as i32;
        format!("próxima Fayr en {}h {:02}m", diff / 60, diff % 60)
    };

    let place = loc.name.as_deref().unwrap_or("Local");
    Some(format!(
        "{place}: Fayr {} · Shuruq {} · Dhuhr {} · Asr {} · Magrib {} · Isha {} ({next_str})",
        fmt_hhmm(fajr),
        fmt_hhmm(sunrise),
        fmt_hhmm(dhuhr),
        fmt_hhmm(asr),
        fmt_hhmm(maghrib),
        fmt_hhmm(isha)
    ))
}

fn fmt_hhmm(mins: f64) -> String {
    let mut m = mins.round() as i32 % 1440;
    if m < 0 {
        m += 1440;
    }
    format!("{:02}:{:02}", m / 60, m % 60)
}

// ============================================================================
// 3. TONALPOHUALLI MEXICA / NAHUA (Correlación histórica de Alfonso Caso)
//    Anclaje: 13 ago 1521 (jul.) / 23 ago 1521 (greg.) = JDN 2276828 = 1 Coatl
// ============================================================================

const CASO_ANCHOR_JDN: i64 = 2_276_828;

struct DaySignInfo {
    nahuatl: &'static str,
    spanish: &'static str,
    direction: &'static str,
    regent: &'static str,
}

const DAY_SIGNS: [DaySignInfo; 20] = [
    DaySignInfo { nahuatl: "Cipactli", spanish: "Caimán", direction: "Oriente (Tlapcopa)", regent: "Tonacatecuhtli" },
    DaySignInfo { nahuatl: "Ehecatl", spanish: "Viento", direction: "Norte (Mictlampa)", regent: "Quetzalcoatl" },
    DaySignInfo { nahuatl: "Calli", spanish: "Casa", direction: "Poniente (Cihuatlampa)", regent: "Tepeyollotl" },
    DaySignInfo { nahuatl: "Cuetzpalin", spanish: "Lagartija", direction: "Sur (Huitztlampa)", regent: "Huehuecoyotl" },
    DaySignInfo { nahuatl: "Coatl", spanish: "Serpiente", direction: "Oriente (Tlapcopa)", regent: "Chalchiuhtlicue" },
    DaySignInfo { nahuatl: "Miquiztli", spanish: "Muerte", direction: "Norte (Mictlampa)", regent: "Tecciztecatl" },
    DaySignInfo { nahuatl: "Mazatl", spanish: "Venado", direction: "Poniente (Cihuatlampa)", regent: "Tlaloc" },
    DaySignInfo { nahuatl: "Tochtli", spanish: "Conejo", direction: "Sur (Huitztlampa)", regent: "Mayahuel" },
    DaySignInfo { nahuatl: "Atl", spanish: "Agua", direction: "Oriente (Tlapcopa)", regent: "Xiuhtecuhtli" },
    DaySignInfo { nahuatl: "Itzcuintli", spanish: "Perro", direction: "Norte (Mictlampa)", regent: "Mictlantecuhtli" },
    DaySignInfo { nahuatl: "Ozomahtli", spanish: "Mono", direction: "Poniente (Cihuatlampa)", regent: "Xochipilli" },
    DaySignInfo { nahuatl: "Malinalli", spanish: "Hierba", direction: "Sur (Huitztlampa)", regent: "Patecatl" },
    DaySignInfo { nahuatl: "Acatl", spanish: "Caña", direction: "Oriente (Tlapcopa)", regent: "Tezcatlipoca" },
    DaySignInfo { nahuatl: "Ocelotl", spanish: "Jaguar", direction: "Norte (Mictlampa)", regent: "Tlazolteotl" },
    DaySignInfo { nahuatl: "Cuauhtli", spanish: "Águila", direction: "Poniente (Cihuatlampa)", regent: "Xipe Totec" },
    DaySignInfo { nahuatl: "Cozcacuauhtli", spanish: "Buitre", direction: "Sur (Huitztlampa)", regent: "Itzpapalotl" },
    DaySignInfo { nahuatl: "Ollin", spanish: "Movimiento", direction: "Oriente (Tlapcopa)", regent: "Xolotl" },
    DaySignInfo { nahuatl: "Tecpatl", spanish: "Pedernal", direction: "Norte (Mictlampa)", regent: "Chalchiuhtotolin" },
    DaySignInfo { nahuatl: "Quiahuitl", spanish: "Lluvia", direction: "Poniente (Cihuatlampa)", regent: "Tonatiuh" },
    DaySignInfo { nahuatl: "Xochitl", spanish: "Flor", direction: "Sur (Huitztlampa)", regent: "Xochiquetzal" },
];

const NAHUATL_NUMBERS: [&str; 13] = [
    "Ce", "Ome", "Yei", "Nahui", "Macuilli", "Chicuace", "Chicome",
    "Chicuei", "Chicnahui", "Mahtlactli", "Mahtlactli once",
    "Mahtlactli omome", "Mahtlactli omei",
];

const LORDS_OF_NIGHT: [(&str, &str); 9] = [
    ("Xiuhtecuhtli", "Señor del Fuego y del Tiempo"),
    ("Itztli", "Señor de la Obsidiana"),
    ("Piltzintecuhtli", "Señor del Sol naciente"),
    ("Cinteotl", "Deidad del Maíz"),
    ("Mictlantecuhtli", "Señor del Mictlán"),
    ("Chalchiuhtlicue", "La de la falda de jade / Aguas"),
    ("Tlazolteotl", "Deidad de la purificación"),
    ("Tepeyollotl", "Corazón del Monte"),
    ("Tlaloc", "Señor de la Lluvia"),
];

const VEINTENAS: [(&str, &str); 19] = [
    ("Atlcahualo", "Cese de las aguas"),
    ("Tlacaxipehualiztli", "Renovación de la tierra"),
    ("Tozoztontli", "Pequeña vigilia"),
    ("Huey Tozoztli", "Gran vigilia"),
    ("Toxcatl", "Sequedad / Ofrenda a Tezcatlipoca"),
    ("Etzalcualiztli", "Comida de maíz y frijol"),
    ("Tecuilhuitontli", "Pequeña fiesta de los señores"),
    ("Huey Tecuilhuitl", "Gran fiesta de los señores"),
    ("Tlaxochimaco", "Ofrenda de las flores"),
    ("Xocotl Huetzi", "Caída de los frutos"),
    ("Ochpaniztli", "Barrimiento de los caminos"),
    ("Teotleco", "Llegada de los dioses"),
    ("Tepeilhuitl", "Fiesta de los cerros"),
    ("Quecholli", "Ave preciosa"),
    ("Panquetzaliztli", "Alzamiento de banderas"),
    ("Atemoztli", "Descenso de las aguas"),
    ("Tititl", "Estiramiento"),
    ("Izcalli", "Resurgimiento"),
    ("Nemontemi", "Cinco días baldíos de cierre solar"),
];

#[derive(Debug, Clone)]
pub struct TonalpohualliDay {
    pub numeral: usize,       // 1..=13
    pub sign_idx: usize,      // 0..=19
    pub cycle_day: usize,     // 1..=260
    pub trecena_num: usize,   // 1..=20
    pub trecena_sign: usize,  // 0..=19
    pub lord_idx: usize,      // 0..=8
}

pub fn gregorian_to_tonalpohualli(date: NaiveDate) -> TonalpohualliDay {
    let delta = gregorian_to_jdn(date) - CASO_ANCHOR_JDN;
    let numeral = (delta.rem_euclid(13) as usize) + 1;
    let sign_idx = (4 + delta).rem_euclid(20) as usize;
    let cycle_day = (104 + delta).rem_euclid(260) as usize + 1;
    let trecena_num = ((cycle_day - 1) / 13) + 1;
    let trecena_sign = ((sign_idx as isize - (numeral as isize - 1)).rem_euclid(20)) as usize;
    let lord_idx = (cycle_day - 1) % 9;

    TonalpohualliDay {
        numeral,
        sign_idx,
        cycle_day,
        trecena_num,
        trecena_sign,
        lord_idx,
    }
}

/// Aproximación del Xiuhpohualli (año solar de 365 días, 18 veintenas + 5 Nemontemi,
/// anclado en 1521 según Alfonso Caso: 2 Xocotl Huetzi = 13 ago 1521 jul.).
fn approx_xiuhpohualli(date: NaiveDate) -> (usize, &'static str, &'static str, String) {
    // En 1521, 2 Xocotl Huetzi (veintena 10, índice 9, día 2 -> día 181 del año solar, 0-based)
    // correspondió a JDN 2276828 (año 3 Calli).
    let delta = gregorian_to_jdn(date) - CASO_ANCHOR_JDN;
    let total = 181 + delta;
    let year_offset = total.div_euclid(365);
    let day_in_year = total.rem_euclid(365) as usize; // 0..364
    let veintena_idx = (day_in_year / 20).min(18);
    let day_in_veintena = if veintena_idx < 18 {
        (day_in_year % 20) + 1
    } else {
        (day_in_year - 360) + 1
    };

    // Portador de año (ciclo de 52 años: 13 numerales x 4 signos Calli/Tochtli/Acatl/Tecpatl)
    // En 1521 era 3 Calli (numeral 3 -> idx 2, portador Calli -> idx 0).
    const BEARERS: [(&str, &str); 4] = [
        ("Calli", "Casa"),
        ("Tochtli", "Conejo"),
        ("Acatl", "Caña"),
        ("Tecpatl", "Pedernal"),
    ];
    let bearer_num = (2 + year_offset).rem_euclid(13) as usize + 1;
    let bearer_idx = year_offset.rem_euclid(4) as usize;
    let (bn, be) = BEARERS[bearer_idx];
    let (vn, ve) = VEINTENAS[veintena_idx];

    (
        day_in_veintena,
        vn,
        ve,
        format!("{bearer_num} {bn} ({be})"),
    )
}

fn compute_tonalpohualli(custom_name: &str, date: NaiveDate, langs: &[String]) -> SourceResult {
    let t = gregorian_to_tonalpohualli(date);
    let sign = &DAY_SIGNS[t.sign_idx];
    let trecena_sign = &DAY_SIGNS[t.trecena_sign];
    let num_nah = NAHUATL_NUMBERS[t.numeral - 1];
    let (lord_name, lord_desc) = LORDS_OF_NIGHT[t.lord_idx];
    let (v_day, v_name, v_desc, year_bearer) = approx_xiuhpohualli(date);

    let nah_only = !langs.is_empty()
        && langs
            .iter()
            .all(|l| matches!(l.to_lowercase().as_str(), "nah" | "nahuatl" | "náhuatl"));

    let badge = if custom_name.trim().is_empty()
        || custom_name.eq_ignore_ascii_case("tonalpohualli")
    {
        "❖ Tonalpohualli".to_string()
    } else {
        custom_name.trim().to_string()
    };

    let tonalli_title = if nah_only {
        format!(
            "{} {} ({} {}) · Tonalli {}/260 · {} · {}",
            t.numeral, sign.nahuatl, num_nah, sign.nahuatl, t.cycle_day, sign.direction, sign.regent
        )
    } else {
        format!(
            "{} {} ({} · {}) · día {}/260 · Rumbo: {} · Regente: {} (correlación Caso)",
            t.numeral,
            sign.nahuatl,
            num_nah,
            sign.spanish,
            t.cycle_day,
            sign.direction,
            sign.regent
        )
    };

    let items = vec![
        TickerItem {
            title: tonalli_title,
            url: None,
            source_name: badge,
        },
        TickerItem {
            title: format!(
                "Trecena {}/20: Ce {} ({}) · día {}/13 · Regente de trecena: {}",
                t.trecena_num,
                trecena_sign.nahuatl,
                trecena_sign.spanish,
                t.numeral,
                trecena_sign.regent
            ),
            url: None,
            source_name: "❖ Trecena".to_string(),
        },
        TickerItem {
            title: format!(
                "Yohualtecuhtli ({}/9 del Tonalpohualli): {} ({})",
                t.lord_idx + 1,
                lord_name,
                lord_desc
            ),
            url: None,
            source_name: "❖ Yohualtecuhtli".to_string(),
        },
        TickerItem {
            title: format!(
                "Día {} de {} ({}) · Año portador {} (ciclo solar de 365 d)",
                v_day, v_name, v_desc, year_bearer
            ),
            url: None,
            source_name: "❖ Xiuhpohualli".to_string(),
        },
    ];

    SourceResult {
        items,
        accent_color: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hebrew_dates_verified() {
        // 1 Tishrei 5787 = 12 sep 2026
        let rh = gregorian_to_hebrew(NaiveDate::from_ymd_opt(2026, 9, 12).unwrap());
        assert_eq!((rh.year, rh.month, rh.day), (5787, 7, 1));
        // 10 Tishrei 5787 (Yom Kipur) = 21 sep 2026
        let yk = gregorian_to_hebrew(NaiveDate::from_ymd_opt(2026, 9, 21).unwrap());
        assert_eq!((yk.year, yk.month, yk.day), (5787, 7, 10));
        // 22 dic 2026 = 12 Tevet 5787
        let d = gregorian_to_hebrew(NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
        assert_eq!((d.year, d.month, d.day), (5787, 10, 12));

        let res = compute_hebrew(
            "Hebreo",
            NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
            &["he".into(), "es".into()],
        );
        for item in &res.items {
            println!("[HEB][{}] {}", item.source_name, item.title);
        }
    }

    #[test]
    fn islamic_dates_verified() {
        let d = gregorian_to_islamic(NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
        assert_eq!(d.year, 1448);
        assert_eq!(d.month, 7); // Rayab
        let loc = LocationConfig {
            name: Some("Santo Domingo".into()),
            lat: 18.4861,
            lon: -69.9312,
        };
        let res = compute_islamic(
            "Hijri",
            NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
            12.0 * 60.0,
            -240.0,
            Some(&loc),
            &["ar".into(), "es".into()],
        );
        for item in &res.items {
            println!("[ISL][{}] {}", item.source_name, item.title);
        }
    }

    #[test]
    fn tonalpohualli_caso_anchor_and_today() {
        // Anclaje de Alfonso Caso: 23 ago 1521 (greg.) = 13 ago 1521 (jul.) = 1 Coatl (día 105)
        let anchor = gregorian_to_tonalpohualli(NaiveDate::from_ymd_opt(1521, 8, 23).unwrap());
        assert_eq!(anchor.numeral, 1);
        assert_eq!(DAY_SIGNS[anchor.sign_idx].nahuatl, "Coatl");
        assert_eq!(anchor.cycle_day, 105);

        let res = compute_tonalpohualli(
            "Tonalpohualli",
            NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
            &["es".into()],
        );
        for item in &res.items {
            println!("[TON][{}] {}", item.source_name, item.title);
        }
    }
}
