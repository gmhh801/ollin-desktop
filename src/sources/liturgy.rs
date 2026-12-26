use crate::config::resolve_relative_path;
use crate::sources::{SourceResult, TickerItem};
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, Timelike, Weekday};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiturgicalColor {
    Purple,
    Rose,
    White,
    Red,
    Green,
}

impl LiturgicalColor {
    pub fn name_es(self) -> &'static str {
        match self {
            Self::Purple => "Morado",
            Self::Rose => "Rosa",
            Self::White => "Blanco",
            Self::Red => "Rojo",
            Self::Green => "Verde",
        }
    }

    pub fn hex(self) -> &'static str {
        match self {
            Self::Purple => "#a855f7",
            Self::Rose => "#f472b6",
            Self::White => "#f59e0b",
            Self::Red => "#ef4444",
            Self::Green => "#22c55e",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "morado" | "violeta" | "purple" | "violet" => Some(Self::Purple),
            "rosa" | "rose" => Some(Self::Rose),
            "blanco" | "dorado" | "white" | "gold" => Some(Self::White),
            "rojo" | "red" => Some(Self::Red),
            "verde" | "green" => Some(Self::Green),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiturgicalDay {
    pub season_name: String,
    pub psalter_week: u8,
    pub sunday_cycle: char,
    pub weekday_cycle: &'static str,
    pub color: LiturgicalColor,
    pub movable_feast: Option<FeastInfo>,
}

#[derive(Debug, Clone)]
pub struct FeastInfo {
    pub name: String,
    pub rank: String,
    pub color: LiturgicalColor,
    pub note: String,
}

#[derive(Debug, Deserialize)]
struct SanctoralFile {
    #[serde(default)]
    days: HashMap<String, SanctoralEntry>,
}

#[derive(Debug, Deserialize)]
struct SanctoralEntry {
    name: String,
    #[serde(default)]
    rank: String,
    #[serde(default)]
    color: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Clone, Copy)]
enum CanonicalHour {
    OfficeOfReadings,
    Lauds,
    Terce,
    Sext,
    None,
    Vespers,
    Compline,
}

impl CanonicalHour {
    fn from_local_hour(h: u32) -> Self {
        match h {
            0..=4 => Self::OfficeOfReadings,
            5..=8 => Self::Lauds,
            9..=11 => Self::Terce,
            12..=14 => Self::Sext,
            15..=17 => Self::None,
            18..=20 => Self::Vespers,
            _ => Self::Compline,
        }
    }

    fn label(self, lang: &str) -> &'static str {
        match (self, lang) {
            (Self::OfficeOfReadings, "la") => "Officium Lectionis",
            (Self::OfficeOfReadings, "el") => "Μεσονυκτικόν",
            (Self::OfficeOfReadings, _) => "Oficio de Lectura",
            (Self::Lauds, "la") => "Laudes Matutinae",
            (Self::Lauds, "el") => "Ὄρθρος",
            (Self::Lauds, _) => "Laudes",
            (Self::Terce, "la") => "Hora Tertia",
            (Self::Terce, "el") => "Τρίτη Ὥρα",
            (Self::Terce, _) => "Tercia",
            (Self::Sext, "la") => "Hora Sexta",
            (Self::Sext, "el") => "Ἕκτη Ὥρα",
            (Self::Sext, _) => "Sexta",
            (Self::None, "la") => "Hora Nona",
            (Self::None, "el") => "Ἐνάτη Ὥρα",
            (Self::None, _) => "Nona",
            (Self::Vespers, "la") => "Vesperae",
            (Self::Vespers, "el") => "Ἑσπερινός",
            (Self::Vespers, _) => "Vísperas",
            (Self::Compline, "la") => "Completorium",
            (Self::Compline, "el") => "Ἀπόδειπνον",
            (Self::Compline, _) => "Completas",
        }
    }
}

struct TrilingualText {
    reference: &'static str,
    es: &'static str,
    la: &'static str,
    el: &'static str,
}

impl TrilingualText {
    fn by_lang(&self, lang: &str) -> &'static str {
        match lang {
            "la" | "lat" | "latin" => self.la,
            "el" | "gr" | "grc" | "greek" | "griego" => self.el,
            _ => self.es,
        }
    }
}

pub fn compute(
    config_path: &Path,
    custom_name: &str,
    mode: &str,
    sanctoral_path: Option<&str>,
    langs: &[String],
) -> SourceResult {
    let now = Local::now();
    compute_for_datetime(
        config_path,
        custom_name,
        mode,
        sanctoral_path,
        langs,
        now.date_naive(),
        now.hour(),
    )
}

pub fn compute_for_datetime(
    config_path: &Path,
    custom_name: &str,
    mode: &str,
    sanctoral_path: Option<&str>,
    langs: &[String],
    date: NaiveDate,
    local_hour: u32,
) -> SourceResult {
    let day = compute_liturgical_day(date);
    let fixed_feast = load_fixed_feast(config_path, sanctoral_path, date);

    // Color litúrgico efectivo: prevalece fiesta móvil, luego solemnidad/fiesta fija, luego tiempo litúrgico
    let effective_color = if let Some(ref mf) = day.movable_feast {
        mf.color
    } else if let Some(ref ff) = fixed_feast {
        if ff.rank.eq_ignore_ascii_case("Solemnidad")
            || ff.rank.eq_ignore_ascii_case("Fiesta")
            || day.color == LiturgicalColor::Green
        {
            ff.color
        } else {
            day.color
        }
    } else {
        day.color
    };

    let active_langs: Vec<String> = if langs.is_empty() {
        vec!["es".to_string()]
    } else {
        langs.iter().map(|l| normalize_lang(l)).collect()
    };

    let mut items = Vec::new();
    let m = mode.trim().to_lowercase();

    if m == "sanctoral" || m == "both" {
        build_sanctoral_items(
            &mut items,
            custom_name,
            &day,
            fixed_feast.as_ref(),
            effective_color,
            date,
        );
    }

    if m == "hours" || m == "both" || (m != "sanctoral") {
        let hour = CanonicalHour::from_local_hour(local_hour);
        build_hours_items(
            &mut items,
            config_path,
            custom_name,
            &day,
            hour,
            date,
            &active_langs,
            effective_color,
        );
    }

    SourceResult {
        items,
        accent_color: Some(effective_color.hex().to_string()),
    }
}

fn normalize_lang(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "la" | "lat" | "latin" | "latín" => "la".to_string(),
        "el" | "gr" | "grc" | "greek" | "griego" => "el".to_string(),
        _ => "es".to_string(),
    }
}

fn lang_tag(lang: &str) -> &'static str {
    match lang {
        "la" => "LA",
        "el" => "EL",
        _ => "ES",
    }
}

fn build_sanctoral_items(
    out: &mut Vec<TickerItem>,
    custom_name: &str,
    day: &LiturgicalDay,
    fixed_feast: Option<&FeastInfo>,
    color: LiturgicalColor,
    date: NaiveDate,
) {
    let badge_day = if custom_name.trim().is_empty() || custom_name.eq_ignore_ascii_case("santoral")
    {
        "✝ Santoral".to_string()
    } else {
        custom_name.trim().to_string()
    };

    if let Some(mf) = &day.movable_feast {
        let note = if mf.note.is_empty() {
            String::new()
        } else {
            format!(" — {}", mf.note)
        };
        out.push(TickerItem {
            title: format!("{} ({}) · Color {}{}", mf.name, mf.rank, mf.color.name_es(), note),
            url: None,
            source_name: badge_day.clone(),
        });
    }

    if let Some(ff) = fixed_feast {
        let note = if ff.note.is_empty() {
            String::new()
        } else {
            format!(" — {}", ff.note)
        };
        let rank_str = if ff.rank.is_empty() {
            String::new()
        } else {
            format!(" ({})", ff.rank)
        };
        out.push(TickerItem {
            title: format!("{}{rank_str}{note}", ff.name),
            url: None,
            source_name: badge_day.clone(),
        });
    } else if day.movable_feast.is_none() {
        out.push(TickerItem {
            title: format!(
                "Feria de {} · {} de {}",
                day.season_name,
                date.day(),
                month_name_es(date.month())
            ),
            url: None,
            source_name: badge_day.clone(),
        });
    }

    out.push(TickerItem {
        title: format!(
            "{} · Ciclo {} / Año {} · Salterio {} · Color {}",
            day.season_name,
            day.sunday_cycle,
            day.weekday_cycle,
            roman_week(day.psalter_week),
            color.name_es()
        ),
        url: None,
        source_name: "☩ Liturgia".to_string(),
    });
}

#[allow(clippy::too_many_arguments)]
fn build_hours_items(
    out: &mut Vec<TickerItem>,
    config_path: &Path,
    custom_name: &str,
    day: &LiturgicalDay,
    hour: CanonicalHour,
    date: NaiveDate,
    langs: &[String],
    color: LiturgicalColor,
) {
    let hour_badge = if custom_name.trim().is_empty() || custom_name.eq_ignore_ascii_case("horas") {
        format!("☩ {}", hour.label("es"))
    } else {
        custom_name.trim().to_string()
    };

    // 1. Encabezado de la Hora Canónica actual
    let hour_names = langs
        .iter()
        .map(|l| hour.label(l))
        .collect::<Vec<_>>()
        .join(" / ");
    out.push(TickerItem {
        title: format!(
            "{} · {} · Salterio {} · Ciclo {} ({})",
            hour_names,
            day.season_name,
            roman_week(day.psalter_week),
            day.sunday_cycle,
            color.name_es()
        ),
        url: None,
        source_name: hour_badge,
    });

    // 2. Invocación inicial de la Hora
    let inv = hour_invocation(hour);
    push_trilingual_item(out, "☩ Invocación", &inv, langs);

    // 3. Antífona Mayor "O" si estamos entre el 17 y el 23 de diciembre
    if let Some(o_ant) = advent_o_antiphon(date) {
        push_trilingual_item(out, "✦ Antífona O", &o_ant, langs);
    }

    // 4. Salterio completo de 4 semanas (150 salmos íntegros desde data/salterio.json,
    //    divididos en bloques cortos de 2 versículos para máxima sincronía en sync_group)
    let psalter_data = load_psalter_json(config_path);
    let psalm_nums = psalms_for_4week_psalter(hour, day.psalter_week, date.weekday());
    let gloria = gloria_patri();

    let mut emitted_from_json = false;
    if let Some(ref psalter) = psalter_data {
        for &lxx_num in &psalm_nums {
            if let Some(entry) = psalter.get(&lxx_num.to_string()) {
                emitted_from_json = true;
                push_psalm_from_json(out, lxx_num, entry, langs);
                push_trilingual_item(out, "☩ Gloria", &gloria, langs);
            }
        }
    }

    // Respaldo embebido si `data/salterio.json` no existiera
    if !emitted_from_json {
        let fallback_strophes = psalm_for_hour_and_day(hour, date.weekday(), day.psalter_week);
        for strophe in &fallback_strophes {
            let psalm_badge = format!("♪ {}", strophe.reference);
            push_trilingual_item(out, &psalm_badge, strophe, langs);
        }
        push_trilingual_item(out, "☩ Gloria", &gloria, langs);
    }

    // 5. Cánticos completos en bloques cortos (Te Deum íntegro 29 versos en Oficio de Lectura,
    //    Benedictus en Laudes, Magnificat en Vísperas, Nunc Dimittis en Completas)
    let canticle_strophes = gospel_canticle_for_hour(hour);
    for strophe in &canticle_strophes {
        let cant_badge = format!("☩ {}", strophe.reference);
        push_trilingual_item(out, &cant_badge, strophe, langs);
    }

    // 6. Antífona Mariana final propia del tiempo litúrgico en Completas
    if matches!(hour, CanonicalHour::Compline) {
        let marian = seasonal_marian_antiphon(date, &day.season_name);
        let m_badge = format!("✦ {}", marian.reference);
        push_trilingual_item(out, &m_badge, &marian, langs);
    }
}

#[derive(Debug, Deserialize)]
struct JsonPsalm {
    es: Vec<String>,
    la: Vec<String>,
    el: Vec<String>,
}

fn load_psalter_json(config_path: &Path) -> Option<HashMap<String, JsonPsalm>> {
    let resolved = resolve_relative_path(config_path, "./data/salterio.json");
    let raw = fs::read_to_string(&resolved).ok()?;
    serde_json::from_str::<HashMap<String, JsonPsalm>>(&raw).ok()
}

/// Etiqueta dual oficial de la Liturgia de las Horas: número hebreo (y número LXX/Vulgata).
fn psalm_dual_label(lxx_num: u16) -> String {
    match lxx_num {
        1..=8 | 148..=150 => format!("Salmo {lxx_num}"),
        9 => "Salmo 9–10 (9)".to_string(),
        10..=112 => format!("Salmo {} ({lxx_num})", lxx_num + 1),
        113 => "Salmo 114–115 (113)".to_string(),
        114 => "Salmo 116A (114)".to_string(),
        115 => "Salmo 116B (115)".to_string(),
        116..=145 => format!("Salmo {} ({lxx_num})", lxx_num + 1),
        146 => "Salmo 147A (146)".to_string(),
        147 => "Salmo 147B (147)".to_string(),
        _ => format!("Salmo {lxx_num}"),
    }
}

/// Emite un salmo íntegro desde `data/salterio.json` en bloques cortos de 2 versículos
/// para alinear frase a frase en `sync_group`.
/// En salmos extensísimos (como Sal 119/118 de 176 versículos), divide en secciones litúrgicas
/// de 16 versículos rotando según el día del mes.
fn push_psalm_from_json(
    out: &mut Vec<TickerItem>,
    lxx_num: u16,
    psalm: &JsonPsalm,
    langs: &[String],
) {
    let max_verses = psalm.es.len().max(psalm.la.len()).max(psalm.el.len());
    if max_verses == 0 {
        return;
    }

    let (start_idx, end_idx) = if max_verses > 32 {
        // Salmos muy largos (p.ej. Sal 119/118 o Sal 78/77): sección litúrgica de 16 versículos
        let num_sections = (max_verses + 15) / 16;
        let day_slot = (Local::now().day() as usize) % num_sections;
        let s = day_slot * 16;
        let e = (s + 16).min(max_verses);
        (s, e)
    } else {
        (0, max_verses)
    };

    let base_label = psalm_dual_label(lxx_num);
    let multi = langs.len() > 1;
    let mut i = start_idx;

    while i < end_idx {
        let j = (i + 2).min(end_idx);
        let verse_range = if i + 1 == j {
            format!("{}", i + 1)
        } else {
            format!("{}-{}", i + 1, j)
        };
        let badge = format!("♪ {base_label}, {verse_range}");

        let formatted = langs
            .iter()
            .map(|lang| {
                let vec = match lang.as_str() {
                    "la" => &psalm.la,
                    "el" => &psalm.el,
                    _ => &psalm.es,
                };
                let slice_text = (i..j)
                    .filter_map(|idx| vec.get(idx))
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let content = if slice_text.is_empty() {
                    "·".to_string()
                } else {
                    slice_text
                };
                if multi {
                    format!("[{}] {}", lang_tag(lang), content)
                } else {
                    content
                }
            })
            .collect::<Vec<_>>()
            .join("  —  ");

        out.push(TickerItem {
            title: formatted,
            url: None,
            source_name: badge,
        });

        i = j;
    }
}

/// Distribución romana post-Vaticano II del Salterio de 4 semanas (números LXX/Vulgata 1..150).
/// Cada hora devuelve sus salmos propios (3 salmos en Oficio de Lectura/Horas, 2–3 en Laudes/Vísperas,
/// y el ciclo semanal oficial de Completas).
fn psalms_for_4week_psalter(hour: CanonicalHour, week: u8, weekday: Weekday) -> Vec<u16> {
    let w = week.clamp(1, 4);
    let d = weekday.num_days_from_sunday() as usize; // 0=Dom .. 6=Sáb
    match hour {
        CanonicalHour::OfficeOfReadings => {
            // Salmo invitatorio 95 (94) + los 3 salmos propios del Salterio de 4 semanas
            let trio: [u16; 3] = match (w, d) {
                (1, 0) => [1, 2, 3],
                (1, 1) => [6, 9, 11],
                (1, 2) => [23, 32, 33],
                (1, 3) => [38, 51, 52],
                (1, 4) => [17, 43, 44],
                (1, 5) => [34, 37, 39],
                (1, _) => [104, 105, 106],

                (2, 0) => [103, 104, 105],
                (2, 1) => [30, 31, 32],
                (2, 2) => [36, 37, 38],
                (2, 3) => [38, 51, 52],
                (2, 4) => [43, 44, 45],
                (2, 5) => [37, 68, 69],
                (2, _) => [105, 106, 107],

                (3, 0) => [144, 145, 146],
                (3, 1) => [49, 50, 51],
                (3, 2) => [67, 68, 69],
                (3, 3) => [88, 89, 90],
                (3, 4) => [88, 89, 91],
                (3, 5) => [68, 69, 70],
                (3, _) => [106, 107, 108],

                (_, 0) => [23, 65, 66],
                (_, 1) => [72, 73, 74],
                (_, 2) => [77, 78, 79],
                (_, 3) => [101, 102, 103],
                (_, 4) => [43, 44, 45],
                (_, 5) => [77, 78, 80],
                _ => [134, 135, 136],
            };
            vec![94, trio[0], trio[1], trio[2]]
        }
        CanonicalHour::Lauds => match (w, d) {
            (1, 0) => vec![62, 149],
            (1, 1) => vec![5, 28],
            (1, 2) => vec![23, 32],
            (1, 3) => vec![35, 46],
            (1, 4) => vec![56, 47],
            (1, 5) => vec![50, 99],
            (1, _) => vec![118, 116],

            (2, 0) => vec![117, 150],
            (2, 1) => vec![41, 18],
            (2, 2) => vec![42, 64],
            (2, 3) => vec![76, 96],
            (2, 4) => vec![79, 80],
            (2, 5) => vec![50, 147],
            (2, _) => vec![91, 8],

            (3, 0) => vec![92, 148],
            (3, 1) => vec![83, 95],
            (3, 2) => vec![84, 66],
            (3, 3) => vec![85, 97],
            (3, 4) => vec![86, 98],
            (3, 5) => vec![50, 99],
            (3, _) => vec![118, 116],

            (_, 0) => vec![117, 150],
            (_, 1) => vec![89, 134],
            (_, 2) => vec![100, 143],
            (_, 3) => vec![107, 145],
            (_, 4) => vec![142, 146],
            (_, 5) => vec![50, 147],
            _ => vec![91, 8],
        },
        CanonicalHour::Terce => match d {
            0 => vec![117, 118, 22],
            1 => vec![118, 119, 120],
            2 => vec![118, 121, 122],
            3 => vec![118, 123, 124],
            4 => vec![118, 125, 126],
            5 => vec![118, 127, 128],
            _ => vec![118, 129, 130],
        },
        CanonicalHour::Sext => match d {
            0 => vec![22, 75, 118],
            1 => vec![118, 120, 121],
            2 => vec![118, 122, 123],
            3 => vec![118, 124, 125],
            4 => vec![118, 126, 127],
            5 => vec![118, 128, 129],
            _ => vec![118, 131, 132],
        },
        CanonicalHour::None => match d {
            0 => vec![110, 111, 118],
            1 => vec![118, 121, 122],
            2 => vec![118, 123, 124],
            3 => vec![118, 125, 126],
            4 => vec![118, 127, 128],
            5 => vec![118, 129, 130],
            _ => vec![118, 132, 133],
        },
        CanonicalHour::Vespers => match (w, d) {
            (1, 0) => vec![109, 113],
            (1, 1) => vec![10, 14],
            (1, 2) => vec![19, 20],
            (1, 3) => vec![26, 29],
            (1, 4) => vec![71, 114],
            (1, 5) => vec![115, 120],
            (1, _) => vec![140, 141],

            (2, 0) => vec![109, 114],
            (2, 1) => vec![44, 45],
            (2, 2) => vec![48, 50],
            (2, 3) => vec![61, 66],
            (2, 4) => vec![71, 72],
            (2, 5) => vec![115, 120],
            (2, _) => vec![118, 15],

            (3, 0) => vec![109, 110],
            (3, 1) => vec![122, 123],
            (3, 2) => vec![124, 130],
            (3, 3) => vec![125, 126],
            (3, 4) => vec![131, 132],
            (3, 5) => vec![134, 135],
            (3, _) => vec![112, 115],

            (_, 0) => vec![109, 111],
            (_, 1) => vec![135, 136],
            (_, 2) => vec![136, 137],
            (_, 3) => vec![138, 139],
            (_, 4) => vec![143, 144],
            (_, 5) => vec![144, 145],
            _ => vec![140, 141],
        },
        CanonicalHour::Compline => match d {
            0 => vec![90],       // Salmo 91 (90)
            1 => vec![85],       // Salmo 86 (85)
            2 => vec![142],      // Salmo 143 (142)
            3 => vec![30, 129],  // Salmo 31 (30) + 130 (129)
            4 => vec![15],       // Salmo 16 (15)
            5 => vec![87],       // Salmo 88 (87)
            _ => vec![4, 133],   // Salmo 4 + 134 (133)
        },
    }
}

/// Las 4 Antífonas Marianas finales de Completas según el Tiempo Litúrgico.
fn seasonal_marian_antiphon(date: NaiveDate, season_name: &str) -> TrilingualText {
    if season_name.contains("Adviento")
        || season_name.contains("Navidad")
        || (date.month() == 1 || (date.month() == 2 && date.day() <= 2))
    {
        TrilingualText {
            reference: "Alma Redemptoris Mater",
            es: "Madre del Redentor, virgen fecunda, puerta del cielo siempre abierta, estrella del mar, ven a librar al pueblo que tropieza y se quiere levantar. Ante la admiración de cielo y tierra, engendraste a tu santo Creador, y permaneces siempre virgen. Recibe el saludo del ángel Gabriel, y ten piedad de nosotros, pecadores.",
            la: "Alma Redemptoris Mater, quae pervia caeli porta manes, et stella maris, succurre cadenti surgere qui curat populo: tu quae genuisti, natura mirante, tuum sanctum Genitorem: Virgo prius ac posterius, Gabrielis ab ore sumens illud Ave, peccatorum miserere.",
            el: "Μῆτερ τοῦ Λυτρωτοῦ, πύλη τοῦ οὐρανοῦ καὶ ἀστὴρ τῆς θαλάσσης, βοήθησον τῷ πίπτοντι λαῷ τῷ ἀναστῆναι σπεύδοντι· σὺ γὰρ ἐγέννησας τὸν σὸν ἅγιον Κτίστην, Παρθένος πρὸ τόκου καὶ μετὰ τόκον· ἐλέησον τοὺς ἁμαρτωλούς.",
        }
    } else if season_name.contains("Cuaresma") || season_name.contains("Semana Santa") {
        TrilingualText {
            reference: "Ave Regina Caelorum",
            es: "Salve, Reina de los cielos y Señora de los ángeles; salve raíz, salve puerta, que dio paso a nuestra luz. Alégrate, virgen gloriosa, entre todas la más bella; salve, agraciada doncella, ruega a Cristo por nosotros.",
            la: "Ave, Regina caelorum, ave, Domina angelorum: salve, radix, salve, porta, ex qua mundo lux est orta. Gaude, Virgo gloriosa, super omnes speciosa; vale, o valde decora, et pro nobis Christum exora.",
            el: "Χαῖρε, Βασίλισσα τῶν οὐρανῶν, χαῖρε, Δέσποινα τῶν ἀγγέλων· χαῖρε ῥίζα, χαῖρε πύλη, δι’ ἧς τῷ κόσμῳ τὸ φῶς ἀνέτειλεν· χαῖρε, Παρθένε ἔνδοξε, καὶ ὑπὲρ ἡμῶν Χριστὸν δυσώπει.",
        }
    } else if season_name.contains("Pascual") {
        TrilingualText {
            reference: "Regina Caeli",
            es: "Reina del cielo, alégrate, aleluya, porque el Señor a quien mereciste llevar, aleluya, resucitó según su palabra, aleluya. Ruega al Señor por nosotros, aleluya.",
            la: "Regina caeli, laetare, alleluia: quia quem meruisti portare, alleluia, resurrexit, sicut dixit, alleluia. Ora pro nobis Deum, alleluia.",
            el: "Βασίλισσα τοῦ οὐρανοῦ, εὐφραίνου, ἀλληλούια· ὅτι ὃν ἠξιώθης βαστάσαι, ἀλληλούια, ἀνέστη καθὼς εἶπεν, ἀλληλούια· πρέσβευε ὑπὲρ ἡμῶν πρὸς τὸν Θεόν, ἀλληλούια.",
        }
    } else {
        TrilingualText {
            reference: "Salve Regina",
            es: "Dios te salve, Reina y Madre de misericordia, vida, dulzura y esperanza nuestra. A ti llamamos los desterrados hijos de Eva; a ti suspiramos, gimiendo y llorando en este valle de lágrimas. Ea, pues, Señora, abogada nuestra, vuelve a nosotros esos tus ojos misericordiosos; y después de este destierro muéstranos a Jesús, fruto bendito de tu vientre. ¡Oh clementísima, oh piadosa, oh dulce Virgen María!",
            la: "Salve, Regina, Mater misericordiae, vita, dulcedo, et spes nostra, salve. Ad te clamamus, exsules filii Hevae; ad te suspiramus, gementes et flentes in hac lacrimarum valle. Eia, ergo, advocata nostra, illos tuos misericordes oculos ad nos converte; et Iesum, benedictum fructum ventris tui, nobis post hoc exsilium ostende. O clemens, o pia, o dulcis Virgo Maria.",
            el: "Χαῖρε, Βασίλισσα, Μῆτερ τοῦ ἐλέους, ζωή, γλυκύτης καὶ ἐλπὶς ἡμῶν, χαῖρε· πρὸς σὲ βοῶμεν οἱ ἐξόριστοι υἱοὶ τῆς Εὔας· ἐπίβλεψον ἐφ’ ἡμᾶς τοὺς οἰκτίρμονάς σου ὀφθαλμούς, καὶ Ἰησοῦν, τὸν εὐλογημένον καρπὸν τῆς κοιλίας σου, ἡμῖν ἀνάδειξον. Ὦ ἐπιεικής, ὦ εὐσεβής, ὦ γλυκεῖα Παρθένε Μαρία.",
        }
    }
}

fn push_trilingual_item(
    out: &mut Vec<TickerItem>,
    badge: &str,
    text: &TrilingualText,
    langs: &[String],
) {
    let multi = langs.len() > 1;
    let formatted = langs
        .iter()
        .map(|l| {
            let content = text.by_lang(l);
            if multi {
                format!("[{}] {}", lang_tag(l), content)
            } else {
                content.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("  —  ");

    out.push(TickerItem {
        title: formatted,
        url: None,
        source_name: badge.to_string(),
    });
}

fn load_fixed_feast(
    config_path: &Path,
    sanctoral_path: Option<&str>,
    date: NaiveDate,
) -> Option<FeastInfo> {
    let raw_path = sanctoral_path.unwrap_or("./data/santoral.toml");
    let resolved = resolve_relative_path(config_path, raw_path);
    let content = fs::read_to_string(&resolved).ok()?;
    let parsed: SanctoralFile = toml::from_str(&content).ok()?;
    let key = format!("{:02}-{:02}", date.month(), date.day());
    let entry = parsed.days.get(&key)?;
    Some(FeastInfo {
        name: entry.name.clone(),
        rank: entry.rank.clone(),
        color: LiturgicalColor::from_str(&entry.color).unwrap_or(LiturgicalColor::White),
        note: entry.note.clone(),
    })
}

/// Algoritmo gregoriano exacto de Meeus/Jones/Butcher para el Domingo de Pascua.
pub fn easter_date(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = ((h + l - 7 * m + 114) / 31) as u32;
    let day = (((h + l - 7 * m + 114) % 31) + 1) as u32;
    NaiveDate::from_ymd_opt(year, month, day).expect("Fecha de Pascua válida")
}

/// Primer Domingo de Adviento: 4 domingos antes del 25 de diciembre (entre 27 nov y 3 dic).
fn first_sunday_of_advent(year: i32) -> NaiveDate {
    let christmas = NaiveDate::from_ymd_opt(year, 12, 25).unwrap();
    let days_since_sunday = christmas.weekday().num_days_from_sunday() as i64;
    let fourth_advent = if days_since_sunday == 0 {
        christmas - ChronoDuration::days(7)
    } else {
        christmas - ChronoDuration::days(days_since_sunday)
    };
    fourth_advent - ChronoDuration::days(21)
}

/// Bautismo del Señor: domingo siguiente al 6 de enero (o 7 de enero si el 6 es domingo).
fn baptism_of_the_lord(year: i32) -> NaiveDate {
    let epiphany = NaiveDate::from_ymd_opt(year, 1, 6).unwrap();
    let days_from_sun = epiphany.weekday().num_days_from_sunday() as i64;
    if days_from_sun == 0 {
        epiphany + ChronoDuration::days(1)
    } else {
        epiphany + ChronoDuration::days(7 - days_from_sun)
    }
}

/// Fiesta de la Sagrada Familia: domingo en la Octava de Navidad, o 30 de diciembre si Navidad es domingo.
fn holy_family_date(year: i32) -> NaiveDate {
    let christmas = NaiveDate::from_ymd_opt(year, 12, 25).unwrap();
    if christmas.weekday() == Weekday::Sun {
        NaiveDate::from_ymd_opt(year, 12, 30).unwrap()
    } else {
        let days_to_sun = 7 - christmas.weekday().num_days_from_sunday() as i64;
        christmas + ChronoDuration::days(days_to_sun)
    }
}

pub fn compute_liturgical_day(date: NaiveDate) -> LiturgicalDay {
    let year = date.year();
    let easter = easter_date(year);
    let ash_wednesday = easter - ChronoDuration::days(46);
    let palm_sunday = easter - ChronoDuration::days(7);
    let pentecost = easter + ChronoDuration::days(49);
    let advent_1 = first_sunday_of_advent(year);
    let christmas = NaiveDate::from_ymd_opt(year, 12, 25).unwrap();
    let baptism = baptism_of_the_lord(year);
    let christ_the_king = advent_1 - ChronoDuration::days(7);

    // El año litúrgico nuevo comienza en el I Domingo de Adviento
    let lit_year = if date >= advent_1 { year + 1 } else { year };
    let sunday_cycle = match lit_year.rem_euclid(3) {
        1 => 'A',
        2 => 'B',
        _ => 'C',
    };
    let weekday_cycle = if lit_year % 2 == 1 { "I" } else { "II" };

    // Fiestas móviles principales
    let movable_feast = if date == baptism {
        Some(FeastInfo {
            name: "Bautismo del Señor".into(),
            rank: "Fiesta".into(),
            color: LiturgicalColor::White,
            note: "Tú eres mi Hijo amado, en ti me complazco".into(),
        })
    } else if date == ash_wednesday {
        Some(FeastInfo {
            name: "Miércoles de Ceniza".into(),
            rank: "Inicio de Cuaresma".into(),
            color: LiturgicalColor::Purple,
            note: "Conviértete y cree en el Evangelio".into(),
        })
    } else if date == palm_sunday {
        Some(FeastInfo {
            name: "Domingo de Ramos en la Pasión del Señor".into(),
            rank: "Semana Santa".into(),
            color: LiturgicalColor::Red,
            note: "¡Hosanna al Hijo de David!".into(),
        })
    } else if date == easter - ChronoDuration::days(3) {
        Some(FeastInfo {
            name: "Jueves Santo".into(),
            rank: "Triduo Pascual".into(),
            color: LiturgicalColor::White,
            note: "Cena del Señor y mandamiento nuevo del amor".into(),
        })
    } else if date == easter - ChronoDuration::days(2) {
        Some(FeastInfo {
            name: "Viernes Santo".into(),
            rank: "Triduo Pascual".into(),
            color: LiturgicalColor::Red,
            note: "Pasión y Muerte del Señor".into(),
        })
    } else if date == easter - ChronoDuration::days(1) {
        Some(FeastInfo {
            name: "Sábado Santo · Vigilia Pascual".into(),
            rank: "Triduo Pascual".into(),
            color: LiturgicalColor::White,
            note: "Silencio ante el sepulcro y luz de Cristo resucitado".into(),
        })
    } else if date == easter {
        Some(FeastInfo {
            name: "Domingo de Pascua de la Resurrección del Señor".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::White,
            note: "¡Aleluya! Verdaderamente ha resucitado el Señor".into(),
        })
    } else if date == easter + ChronoDuration::days(39) {
        Some(FeastInfo {
            name: "Ascensión del Señor".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::White,
            note: "Estaré con ustedes todos los días hasta el fin del mundo".into(),
        })
    } else if date == pentecost {
        Some(FeastInfo {
            name: "Domingo de Pentecostés".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::Red,
            note: "Ven, Espíritu Santo, llena los corazones de tus fieles".into(),
        })
    } else if date == pentecost + ChronoDuration::days(1) {
        Some(FeastInfo {
            name: "Bienaventurada Virgen María, Madre de la Iglesia".into(),
            rank: "Memoria".into(),
            color: LiturgicalColor::White,
            note: "Mujer, ahí tienes a tu hijo".into(),
        })
    } else if date == pentecost + ChronoDuration::days(7) {
        Some(FeastInfo {
            name: "Santísima Trinidad".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::White,
            note: "Gloria al Padre, al Hijo y al Espíritu Santo".into(),
        })
    } else if date == pentecost + ChronoDuration::days(11) {
        Some(FeastInfo {
            name: "Santísimo Cuerpo y Sangre de Cristo (Corpus Christi)".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::White,
            note: "Yo soy el pan vivo bajado del cielo".into(),
        })
    } else if date == pentecost + ChronoDuration::days(19) {
        Some(FeastInfo {
            name: "Sagrado Corazón de Jesús".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::White,
            note: "Aprended de mí, que soy manso y humilde de corazón".into(),
        })
    } else if date == christ_the_king {
        Some(FeastInfo {
            name: "Nuestro Señor Jesucristo, Rey del Universo".into(),
            rank: "Solemnidad".into(),
            color: LiturgicalColor::White,
            note: "Último domingo del año litúrgico".into(),
        })
    } else if date == holy_family_date(year) {
        Some(FeastInfo {
            name: "Sagrada Familia de Jesús, María y José".into(),
            rank: "Fiesta".into(),
            color: LiturgicalColor::White,
            note: "Modelo de comunión y hogar".into(),
        })
    } else {
        None
    };

    // Determinación del tiempo litúrgico, semana del salterio y color base
    let (season_name, psalter_week, color) = if date >= christmas || date <= baptism {
        ("Tiempo de Navidad".to_string(), 1u8, LiturgicalColor::White)
    } else if date >= advent_1 && date < christmas {
        let week = ((date - advent_1).num_days() / 7 + 1).clamp(1, 4) as u8;
        let is_gaudete = week == 3 && date.weekday() == Weekday::Sun;
        let c = if is_gaudete {
            LiturgicalColor::Rose
        } else {
            LiturgicalColor::Purple
        };
        let label = if date.month() == 12 && date.day() >= 17 {
            format!("Adviento {} (Feria mayor)", roman_week(week))
        } else {
            format!("Adviento {}", roman_week(week))
        };
        (label, week, c)
    } else if date >= ash_wednesday && date < easter {
        let first_sun_lent = ash_wednesday + ChronoDuration::days(4);
        if date < first_sun_lent {
            ("Cuaresma (Ceniza)".to_string(), 4, LiturgicalColor::Purple)
        } else if date >= palm_sunday {
            let c = if date == palm_sunday || date == easter - ChronoDuration::days(2) {
                LiturgicalColor::Red
            } else {
                LiturgicalColor::Purple
            };
            ("Semana Santa".to_string(), 2, c)
        } else {
            let week = ((date - first_sun_lent).num_days() / 7 + 1).clamp(1, 5) as u8;
            let is_laetare = week == 4 && date.weekday() == Weekday::Sun;
            let c = if is_laetare {
                LiturgicalColor::Rose
            } else {
                LiturgicalColor::Purple
            };
            let pw = ((week - 1) % 4) + 1;
            (format!("Cuaresma {}", roman_week(week)), pw, c)
        }
    } else if date >= easter && date <= pentecost {
        let week = ((date - easter).num_days() / 7 + 1).clamp(1, 7) as u8;
        let pw = ((week - 1) % 4) + 1;
        let c = if date == pentecost {
            LiturgicalColor::Red
        } else {
            LiturgicalColor::White
        };
        (format!("Tiempo Pascual {}", roman_week(week)), pw, c)
    } else {
        // Tiempo Ordinario (I parte tras Bautismo, II parte tras Pentecostés)
        let ord_week: i64 = if date < ash_wednesday {
            ((date - baptism).num_days() / 7) + 1
        } else {
            let weeks_until_advent = (advent_1 - date).num_days() / 7;
            (34 - weeks_until_advent).clamp(1, 34)
        };
        let pw = (((ord_week - 1).rem_euclid(4)) + 1) as u8;
        (
            format!("Tiempo Ordinario (Sem. {ord_week})"),
            pw,
            LiturgicalColor::Green,
        )
    };

    LiturgicalDay {
        season_name,
        psalter_week,
        sunday_cycle,
        weekday_cycle,
        color,
        movable_feast,
    }
}

fn roman_week(w: u8) -> &'static str {
    match w {
        1 => "I",
        2 => "II",
        3 => "III",
        4 => "IV",
        5 => "V",
        6 => "VI",
        7 => "VII",
        _ => "I",
    }
}

fn month_name_es(m: u32) -> &'static str {
    match m {
        1 => "enero",
        2 => "febrero",
        3 => "marzo",
        4 => "abril",
        5 => "mayo",
        6 => "junio",
        7 => "julio",
        8 => "agosto",
        9 => "septiembre",
        10 => "octubre",
        11 => "noviembre",
        _ => "diciembre",
    }
}

fn hour_invocation(hour: CanonicalHour) -> TrilingualText {
    match hour {
        CanonicalHour::Lauds | CanonicalHour::OfficeOfReadings => TrilingualText {
            reference: "Sal 51(50), 17",
            es: "Señor, ábreme los labios, y mi boca proclamará tu alabanza.",
            la: "Domine, labia mea aperies, et os meum annuntiabit laudem tuam.",
            el: "Κύριε, τὰ χείλη μου ἀνοίξεις, καὶ τὸ στόμα μου ἀναγγελεῖ τὴν αἴνεσίν σου.",
        },
        _ => TrilingualText {
            reference: "Sal 70(69), 2",
            es: "Dios mío, ven en mi auxilio; Señor, date prisa en socorrerme.",
            la: "Deus, in adiutorium meum intende; Domine, ad adiuvandum me festina.",
            el: "Ὁ Θεός, εἰς τὴν βοήθειάν μου πρόσχες· Κύριε, εἰς τὸ βοηθῆσαί μοι σπεῦσον.",
        },
    }
}

fn advent_o_antiphon(date: NaiveDate) -> Option<TrilingualText> {
    if date.month() != 12 {
        return None;
    }
    match date.day() {
        17 => Some(TrilingualText {
            reference: "O Sapientia",
            es: "¡Oh Sabiduría, que brotaste de los labios del Altísimo y dispones todo con firmeza y suavidad: ven y enséñanos el camino de la prudencia!",
            la: "O Sapientia, quae ex ore Altissimi prodiisti, fortiter suaviterque disponens omnia: veni ad docendum nos viam prudentiae.",
            el: "Ὦ Σοφία, ἡ ἐκ στόματος τοῦ Ὑψίστου προελθοῦσα, ἰσχυρῶς καὶ χρηστῶς διοικοῦσα τὰ πάντα· ἐλθὲ τοῦ διδάξαι ἡμᾶς ὁδὸν φρονήσεως.",
        }),
        18 => Some(TrilingualText {
            reference: "O Adonai",
            es: "¡Oh Adonai, Pastor de la casa de Israel, que te apareciste a Moisés en la zarza ardiente: ven a librarnos con el poder de tu brazo!",
            la: "O Adonai, et Dux domus Israel, qui Moysi in igne flammae rubi apparuisti: veni ad redimendum nos in brachio extento.",
            el: "Ὦ Ἀδωναΐ καὶ ἡγεμὼν οἴκου Ἰσραήλ, ὁ τῷ Μωϋσεῖ ἐν φλογὶ πυρὸς βάτου ὀφθείς· ἐλθὲ τοῦ λυτρώσασθαι ἡμᾶς ἐν βραχίονι ὑψηλῷ.",
        }),
        19 => Some(TrilingualText {
            reference: "O Radix Iesse",
            es: "¡Oh Renuevo del tronco de Jesé, que te alzas como un signo para los pueblos: ven a librarnos, no tardes más!",
            la: "O Radix Iesse, qui stas in signum populorum: veni ad liberandum nos, iam noli tardare.",
            el: "Ὦ Ῥίζα τοῦ Ἰεσσαί, ἡ ἑστῶσα εἰς σημεῖον τῶν λαῶν· ἐλθὲ τοῦ ἐλευθερῶσαι ἡμᾶς, μηκέτι χρονίσῃς.",
        }),
        20 => Some(TrilingualText {
            reference: "O Clavis David",
            es: "¡Oh Llave de David y Cetro de la casa de Israel, que abres y nadie puede cerrar: ven y libra a los cautivos que viven en tinieblas!",
            la: "O Clavis David, et sceptrum domus Israel, qui aperis et nemo claudit: veni, et educ vinctum de domo carceris, sedentem in tenebris.",
            el: "Ὦ Κλεὶς τοῦ Δαυΐδ καὶ σκῆπτρον οἴκου Ἰσραήλ, ὁ ἀνοίγων καὶ οὐδεὶς κλείει· ἐλθὲ καὶ ἐξάγαγε δεσμίους ἐκ σκότους.",
        }),
        21 => Some(TrilingualText {
            reference: "O Oriens",
            es: "¡Oh Sol que naces de lo alto, Resplandor de la luz eterna, Sol de justicia: ven ahora a iluminar a los que viven en tinieblas y en sombra de muerte!",
            la: "O Oriens, splendor lucis aeternae, et sol iustitiae: veni, et illumina sedentes in tenebris et umbra mortis.",
            el: "Ὦ Ἀνατολή, ἀπαύγασμα φωτὸς ἀϊδίου καὶ ἥλιε δικαιοσύνης· ἐλθὲ καὶ φώτισον τοὺς ἐν σκότει καὶ σκιᾷ θανάτου καθημένους.",
        }),
        22 => Some(TrilingualText {
            reference: "O Rex Gentium",
            es: "¡Oh Rey de las naciones y Deseado de los pueblos, Piedra angular de la Iglesia: ven y salva al hombre que formaste del barro de la tierra!",
            la: "O Rex gentium, et desideratus earum, lapisque angularis, qui facis utraque unum: veni, et salva hominem, quem de limo formasti.",
            el: "Ὦ Βασιλεῦ τῶν ἐθνῶν καὶ προσδοκία αὐτῶν, λίθε ἀκρογωνιαῖε· ἐλθὲ καὶ σῶσον τὸν ἄνθρωπον, ὃν ἀπὸ χοὸς ἔπλασας.",
        }),
        23 => Some(TrilingualText {
            reference: "O Emmanuel",
            es: "¡Oh Emmanuel, Rey y Legislador nuestro, esperanza de las naciones y Salvador de los pueblos: ven a salvarnos, Señor Dios nuestro!",
            la: "O Emmanuel, Rex et legifer noster, exspectatio gentium, et Salvator earum: veni ad salvandum nos, Domine, Deus noster.",
            el: "Ὦ Ἐμμανουήλ, Βασιλεῦ καὶ νομοθέτα ἡμῶν, προσδοκία ἐθνῶν καὶ Σωτὴρ αὐτῶν· ἐλθὲ τοῦ σῶσαι ἡμᾶς, Κύριε ὁ Θεὸς ἡμῶν.",
        }),
        _ => None,
    }
}

fn gloria_patri() -> TrilingualText {
    TrilingualText {
        reference: "Gloria Patri",
        es: "Gloria al Padre, y al Hijo, y al Espíritu Santo. Como era en el principio, ahora y siempre, por los siglos de los siglos. Amén.",
        la: "Gloria Patri, et Filio, et Spiritui Sancto. Sicut erat in principio, et nunc, et semper, et in saecula saeculorum. Amen.",
        el: "Δόξα Πατρὶ καὶ Υἱῷ καὶ Ἁγίῳ Πνεύματι· καὶ νῦν καὶ ἀεὶ καὶ εἰς τοὺς αἰῶνας τῶν αἰώνων. Ἀμήν.",
    }
}

fn gospel_canticle_for_hour(hour: CanonicalHour) -> Vec<TrilingualText> {
    match hour {
        CanonicalHour::Lauds => vec![
            TrilingualText {
                reference: "Benedictus (Lc 1, 68-71)",
                es: "Bendito sea el Señor, Dios de Israel, porque ha visitado y redimido a su pueblo, suscitándonos una fuerza de salvación en la casa de David, su siervo, según lo había predicho desde antiguo por boca de sus santos profetas: es la salvación que nos libra de nuestros enemigos y de la mano de todos los que nos odian.",
                la: "Benedictus Dominus Deus Israel, quia visitavit et fecit redemptionem plebi suae, et erexit cornu salutis nobis in domo David pueri sui, sicut locutus est per os sanctorum, qui a saeculo sunt, prophetarum eius, salutem ex inimicis nostris et de manu omnium, qui oderunt nos.",
                el: "Εὐλογητὸς Κύριος ὁ Θεὸς τοῦ Ἰσραήλ, ὅτι ἐπεσκέψατο καὶ ἐποίησεν λύτρωσιν τῷ λαῷ αὐτοῦ, καὶ ἤγειρεν κέρας σωτηρίας ἡμῖν ἐν οἴκῳ Δαυὶδ παιδὸς αὐτοῦ, καθὼς ἐλάλησεν διὰ στόματος τῶν ἁγίων ἀπ’ αἰῶνος προφητῶν αὐτοῦ, σωτηρίαν ἐξ ἐχθρῶν ἡμῶν καὶ ἐκ χειρὸς πάντων τῶν μισούντων ἡμᾶς.",
            },
            TrilingualText {
                reference: "Benedictus (Lc 1, 72-75)",
                es: "Así ha realizado la misericordia que tuvo con nuestros padres, recordando su santa alianza y el juramento que juró a nuestro padre Abrahán para concedernos que, libres de temor, arrancados de la mano de los enemigos, le sirvamos con santidad y justicia, en su presencia, todos nuestros días.",
                la: "Ad faciendam misericordiam cum patribus nostris et memorari testamenti sui sancti, iusiurandum, quod iuravit ad Abraham patrem nostrum, daturum se nobis, ut sine timore, de manu inimicorum nostrorum liberati, serviamus illi in sanctitate et iustitia coram ipso omnibus diebus nostris.",
                el: "Ποιῆσαι ἔλεος μετὰ τῶν πατέρων ἡμῶν καὶ μνησθῆναι διαθήκης ἁγίας αὐτοῦ, ὅρκον ὃν ὤμοσεν πρὸς Ἀβραὰμ τὸν πατέρα ἡμῶν, τοῦ δοῦναι ἡμῖν ἀφόβως ἐκ χειρὸς ἐχθρῶν ῥυσθέντας λατρεύειν αὐτῷ ἐν ὁσιότητι καὶ δικαιοσύνῃ ἐνώπιον αὐτοῦ πάσαις ταῖς ἡμέραις ἡμῶν.",
            },
            TrilingualText {
                reference: "Benedictus (Lc 1, 76-79)",
                es: "Y a ti, niño, te llamarán profeta del Altísimo, porque irás delante del Señor a preparar sus caminos, anunciando a su pueblo la salvación, el perdón de sus pecados. Por la entrañable misericordia de nuestro Dios, nos visitará el sol que nace de lo alto, para iluminar a los que viven en tinieblas y en sombra de muerte, para guiar nuestros pasos por el camino de la paz.",
                la: "Et tu, puer, propheta Altissimi vocaberis: praeibis enim ante faciem Domini parare vias eius, ad dandam scientiam salutis plebi eius in remissionem peccatorum eorum, per viscera misericordiae Dei nostri, in quibus visitabit nos Oriens ex alto, illuminare his, qui in tenebris et in umbra mortis sedent, ad dirigendos pedes nostros in viam pacis.",
                el: "Καὶ σὺ δέ, παιδίον, προφήτης Ὑψίστου κληθήσῃ· προπορεύσῃ γὰρ ἐνώπιον Κυρίου ἑτοιμάσαι ὁδοὺς αὐτοῦ, τοῦ δοῦναι γνῶσιν σωτηρίας τῷ λαῷ αὐτοῦ ἐν ἀφέσει ἁμαρτιῶν αὐτῶν, διὰ σπλάγχνα ἐλέους Θεοῦ ἡμῶν, ἐν οἷς ἐπισκέψεται ἡμᾶς ἀνατολὴ ἐξ ὕψους, ἐπιφᾶναι τοῖς ἐν σκότει καὶ σκιᾷ θανάτου καθημένοις, τοῦ κατευθῦναι τοὺς πόδας ἡμῶν εἰς ὁδὸν εἰρήνης.",
            },
        ],
        CanonicalHour::Vespers => vec![
            TrilingualText {
                reference: "Magnificat (Lc 1, 46-49)",
                es: "Proclama mi alma la grandeza del Señor, se alegra mi espíritu en Dios, mi salvador; porque ha mirado la humillación de su esclava. Desde ahora me felicitarán todas las generaciones, porque el Poderoso ha hecho obras grandes por mí: su nombre es santo.",
                la: "Magnificat anima mea Dominum, et exsultavit spiritus meus in Deo salvatore meo, quia respexit humilitatem ancillae suae. Ecce enim ex hoc beatam me dicent omnes generationes, quia fecit mihi magna, qui potens est, et sanctum nomen eius.",
                el: "Μεγαλύνει ἡ ψυχή μου τὸν Κύριον, καὶ ἠγαλλίασεν τὸ πνεῦμά μου ἐπὶ τῷ Θεῷ τῷ σωτῆρί μου, ὅτι ἐπέβλεψεν ἐπὶ τὴν ταπείνωσιν τῆς δούλης αὐτοῦ· ἰδοὺ γὰρ ἀπὸ τοῦ νῦν μακαριοῦσίν με πᾶσαι αἱ γενεαί, ὅτι ἐποίησέν μοι μεγάλα ὁ δυνατός, καὶ ἅγιον τὸ ὄνομα αὐτοῦ.",
            },
            TrilingualText {
                reference: "Magnificat (Lc 1, 50-53)",
                es: "Y su misericordia llega a sus fieles de generación en generación. Él hace proezas con su brazo: dispersa a los soberbios de corazón, derriba del trono a los poderosos y enaltece a los humildes, a los hambrientos los colma de bienes y a los ricos los despide vacíos.",
                la: "Et misericordia eius in progenies et progenies timentibus eum. Fecit potentiam in brachio suo, dispersit superbos mente cordis sui; deposuit potentes de sede et exaltavit humiles; esurientes implevit bonis et divites dimisit inanes.",
                el: "Καὶ τὸ ἔλεος αὐτοῦ εἰς γενεὰς καὶ γενεὰς τοῖς φοβουμένοις αὐτόν. Ἐποίησεν κράτος ἐν βραχίονι αὐτοῦ, διεσκόρπισεν ὑπερηφάνους διανοίᾳ καρδίας αὐτῶν· καθεῖλεν δυνάστας ἀπὸ θρόνων καὶ ὕψωσεν ταπεινούς, πεινῶντας ἐνέπλησεν ἀγαθῶν καὶ πλουτοῦντας ἐξαπέστειλεν κενούς.",
            },
            TrilingualText {
                reference: "Magnificat (Lc 1, 54-55)",
                es: "Auxilia a Israel, su siervo, acordándose de la misericordia —como lo había prometido a nuestros padres— en favor de Abrahán y su descendencia por siempre.",
                la: "Suscepit Israel puerum suum, recordatus misericordiae, sicut locutus est ad patres nostros, Abraham et semini eius in saecula.",
                el: "Ἀντελάβετο Ἰσραὴλ παιδὸς αὐτοῦ, μνησθῆναι ἐλέους, καθὼς ἐλάλησεν πρὸς τοὺς πατέρας ἡμῶν, τῷ Ἀβραὰμ καὶ τῷ σπέρματι αὐτοῦ εἰς τὸν αἰῶνα.",
            },
        ],
        CanonicalHour::Compline => vec![TrilingualText {
            reference: "Nunc Dimittis (Lc 2, 29-32)",
            es: "Ahora, Señor, según tu promesa, puedes dejar a tu siervo irse en paz. Porque mis ojos han visto a tu Salvador, a quien has presentado ante todos los pueblos: luz para alumbrar a las naciones y gloria de tu pueblo Israel.",
            la: "Nunc dimittis servum tuum, Domine, secundum verbum tuum in pace: quia viderunt oculi mei salutare tuum, quod parasti ante faciem omnium populorum: lumen ad revelationem gentium, et gloriam plebis tuae Israel.",
            el: "Νῦν ἀπολύεις τὸν δοῦλόν σου, Δέσποτα, κατὰ τὸ ῥῆμά σου ἐν εἰρήνῃ· ὅτι εἶδον οἱ ὀφθαλμοί μου τὸ σωτήριόν σου, ὃ ἡτοίμασας κατὰ πρόσωπον πάντων τῶν λαῶν, φῶς εἰς ἀποκάλυψιν ἐθνῶν καὶ δόξαν λαοῦ σου Ἰσραήλ.",
        }],
        CanonicalHour::OfficeOfReadings => vec![
            TrilingualText {
                reference: "Te Deum (1-4)",
                es: "A ti, oh Dios, te alabamos, a ti, Señor, te reconocemos. A ti, eterno Padre, te venera toda la creación. Los ángeles todos, los cielos y todas las potestades te honran. Los querubines y serafines te cantan sin cesar:",
                la: "Te Deum laudamus: te Dominum confitemur. Te aeternum Patrem omnis terra veneratur. Tibi omnes Angeli, tibi Caeli et universae Potestates, tibi Cherubim et Seraphim incessabili voce proclamant:",
                el: "Σὲ τὸν Θεὸν αἰνοῦμεν, σὲ Κύριον ὁμολογοῦμεν· σὲ αἰώνιον Πατέρα πᾶσα ἡ γῆ μεγαλύνει. Σοὶ πάντες οἱ Ἄγγελοι, σοὶ οἱ οὐρανοὶ καὶ πᾶσαι αἱ Δυνάμεις, σοὶ Χερουβὶμ καὶ Σεραφὶμ ἀκαταπαύστῳ φωνῇ ἀνακράζουσιν·",
            },
            TrilingualText {
                reference: "Te Deum (5-9)",
                es: "Santo, Santo, Santo es el Señor, Dios del universo. Los cielos y la tierra están llenos de la majestad de tu gloria. A ti te ensalza el glorioso coro de los apóstoles, la multitud admirable de los profetas, el blanco ejército de los mártires.",
                la: "Sanctus, Sanctus, Sanctus, Dominus Deus Sabaoth. Pleni sunt caeli et terra maiestatis gloriae tuae. Te gloriosus Apostolorum chorus, te Prophetarum laudabilis numerus, te Martyrum candidatus laudat exercitus.",
                el: "Ἅγιος, Ἅγιος, Ἅγιος Κύριος ὁ Θεὸς Σαβαώθ· πλήρης ὁ οὐρανὸς καὶ ἡ γῆ τῆς μεγαλωσύνης τῆς δόξης σου. Σὲ ὁ ἔνδοξος τῶν Ἀποστόλων χορός, σὲ ὁ τῶν Προφητῶν αἰνετὸς ἀριθμός, σὲ ὁ τῶν Μαρτύρων λευκοφόρος ὑμνεῖ στρατός.",
            },
            TrilingualText {
                reference: "Te Deum (10-13)",
                es: "A ti la Iglesia santa, extendida por toda la tierra, te aclama: Padre de inmensa majestad, Hijo único y verdadero, digno de adoración, Espíritu Santo, Defensor.",
                la: "Te per orbem terrarum sancta confitetur Ecclesia: Patrem immensae maiestatis; venerandum tuum verum et unicum Filium; Sanctum quoque Paraclitum Spiritum.",
                el: "Σὲ κατὰ πᾶσαν τὴν οἰκουμένην ἡ ἁγία ὁμολογεῖ Ἐκκλησία· Πατέρα ἀπείρου μεγαλωσύνης, τὸν προσκυνητόν σου ἀληθινὸν καὶ μονογενῆ Υἱόν, καὶ τὸ Ἅγιον Παράκλητον Πνεῦμα.",
            },
            TrilingualText {
                reference: "Te Deum (14-17)",
                es: "Tú eres el Rey de la gloria, Cristo. Tú eres el Hijo único del Padre. Tú, para liberar al hombre, aceptaste la condición humana sin desdeñar el seno de la Virgen. Tú, rotas las cadenas de la muerte, abriste a los creyentes el reino del cielo.",
                la: "Tu Rex gloriae, Christe. Tu Patris sempiternus es Filius. Tu, ad liberandum suscepturus hominem, non horruisti Virginis uterum. Tu, devicto mortis aculeo, aperuisti credentibus regna caelorum.",
                el: "Σὺ Βασιλεὺς τῆς δόξης, Χριστέ· σὺ τοῦ Πατρὸς ἀΐδιος εἶ Υἱός· σὺ πρὸς ἀπολύτρωσιν ἀναλαβὼν τὸν ἄνθρωπον οὐκ ἐβδελύξω Παρθένου μήτραν· σὺ νικήσας τοῦ θανάτου τὸ κέντρον ἤνοιξας τοῖς πιστεύουσιν τὴν βασιλείαν τῶν οὐρανῶν.",
            },
            TrilingualText {
                reference: "Te Deum (18-21)",
                es: "Tú te sientas a la derecha de Dios en la gloria del Padre. Creemos que un día has de venir como juez. Te rogamos, pues, que vengas en ayuda de tus siervos, a quienes redimiste con tu preciosa sangre. Haz que en la gloria eterna nos asociemos a tus santos.",
                la: "Tu ad dexteram Dei sedes, in gloria Patris. Iudex crederis esse venturus. Te ergo quaesumus, tuis famulis subveni, quos pretioso sanguine redemisti. Aeterna fac cum sanctis tuis in gloria numerari.",
                el: "Σὺ ἐκ δεξιῶν τοῦ Θεοῦ κάθησαι ἐν δόξῃ τοῦ Πατρός· Κριτὴς πιστεύῃ ἐλεύσεσθαι. Σοῦ οὖν δεόμεθα, τοῖς σοῖς δούλοις βοήθησον, οὓς τιμίῳ αἵματι ἐλυτρώσω· αἰωνίῳ ποίησον μετὰ τῶν ἁγίων σου δόξῃ συναριθμηθῆναι.",
            },
            TrilingualText {
                reference: "Te Deum (22-25)",
                es: "Salva a tu pueblo, Señor, y bendice tu heredad; sé su pastor, y ensálzalo eternamente. Día tras día te bendecimos y alabamos tu nombre para siempre, por eternidad de eternidades.",
                la: "Salvum fac populum tuum, Domine, et benedic hereditati tuae. Et rege eos, et extolle illos usque in aeternum. Per singulos dies benedicimus te; et laudamus nomen tuum in saeculum, et in saeculum saeculi.",
                el: "Σῶσον τὸν λαόν σου, Κύριε, καὶ εὐλόγησον τὴν κληρονομίαν σου· καὶ ποίμανον αὐτοὺς καὶ ἔπαρον αὐτοὺς ἕως τοῦ αἰῶνος. Καθ’ ἑκάστην ἡμέραν εὐλογήσομέν σε καὶ αἰνέσομεν τὸ ὄνομά σου εἰς τὸν αἰῶνα.",
            },
            TrilingualText {
                reference: "Te Deum (26-29)",
                es: "Dígnate, Señor, en este día guardarnos del pecado. Ten piedad de nosotros, Señor, ten piedad de nosotros. Que tu misericordia, Señor, venga sobre nosotros, como lo esperamos de ti. En ti, Señor, puse mi esperanza: no me vea nunca defraudado.",
                la: "Dignare, Domine, die isto sine peccato nos custodire. Miserere nostri, Domine, miserere nostri. Fiat misericordia tua, Domine, super nos, quemadmodum speravimus in te. In te, Domine, speravi: non confundar in aeternum.",
                el: "Καταξίωσον, Κύριε, ἐν τῇ ἡμέρᾳ ταύτῃ ἀναμαρτήτους φυλαχθῆναι ἡμᾶς· ἐλέησον ἡμᾶς, Κύριε, ἐλέησον ἡμᾶς· γένοιτο, Κύριε, τὸ ἔλεός σου ἐφ’ ἡμᾶς καθάπερ ἠλπίσαμεν ἐπὶ σέ· ἐπὶ σοί, Κύριε, ἤλπισα, μὴ καταισχυνθείην εἰς τὸν αἰῶνα.",
            },
        ],
        _ => Vec::new(),
    }
}

/// Salmos completos por estrofas según Hora Canónica y día de la semana (Vulgata / LXX / Español).
fn psalm_for_hour_and_day(
    hour: CanonicalHour,
    weekday: Weekday,
    psalter_week: u8,
) -> Vec<TrilingualText> {
    match hour {
        CanonicalHour::OfficeOfReadings => match psalter_week {
            1 | 3 => vec![
                TrilingualText {
                    reference: "Salmo 19 (18), 2-5",
                    es: "El cielo proclama la gloria de Dios, el firmamento pregona la obra de sus manos: el día al día le pasa el mensaje, la noche a la noche se lo susurra. Sin que hablen, sin que pronuncien, sin que resuene su voz, a toda la tierra alcanza su pregón y hasta los límites del orbe su lenguaje.",
                    la: "Caeli enarrant gloriam Dei, et opera manuum eius annuntiat firmamentum. Dies diei eructat verbum, et nox nocti indicat scientiam. Non sunt loquelae neque sermones, quorum non audiantur voces eorum. In omnem terram exivit sonus eorum, et in fines orbis terrae verba eorum.",
                    el: "Οἱ οὐρανοὶ διηγοῦνται δόξαν Θεοῦ, ποίησιν δὲ χειρῶν αὐτοῦ ἀναγγέλλει τὸ στερέωμα. Ἡμέρα τῇ ἡμέρᾳ ἐρεύγεται ῥῆμα, καὶ νὺξ νυκτὶ ἀναγγέλλει γνῶσιν. Οὐκ εἰσὶν λαλιαὶ οὐδὲ λόγοι, ὧν οὐχὶ ἀκούονται αἱ φωναὶ αὐτῶν· εἰς πᾶσαν τὴν γῆν ἐξῆλθεν ὁ φθόγγος αὐτῶν.",
                },
                TrilingualText {
                    reference: "Salmo 19 (18), 6-7",
                    es: "Allí le ha puesto su tienda al sol: él sale como el esposo de su alcoba, contento como un héroe, a recorrer su camino. Asoma por un extremo del cielo, y su órbita llega al otro extremo: nada se libra de su calor.",
                    la: "In sole posuit tabernaculum suum; et ipse tamquam sponsus procedens de thalamo suo, exsultavit ut gigas ad currendam viam. A summo caelo egressio eius, et occursus eius usque ad summum eius: nec est qui se abscondat a calore eius.",
                    el: "Ἐν τῷ ἡλίῳ ἔθετο τὸ σκήνωμα αὐτοῦ· καὶ αὐτὸς ὡς νυμφίος ἐκπορευόμενος ἐκ παστοῦ αὐτοῦ ἀγαλλιάσεται ὡς γίγας δραμεῖν ὁδόν. Ἀπ’ ἄκρου τοῦ οὐρανοῦ ἡ ἔξοδος αὐτοῦ, καὶ οὐκ ἔστιν ὃς ἀποκρυβήσεται τὴν θέρμην αὐτοῦ.",
                },
                TrilingualText {
                    reference: "Salmo 19 (18), 8-11",
                    es: "La ley del Señor es perfecta y es descanso del alma; el precepto del Señor es fiel e instruye al ignorante; los mandatos del Señor son rectos y alegran el corazón; la norma del Señor es límpida y da luz a los ojos. La voluntad del Señor es pura y eternamente estable; los mandamientos del Señor son verdaderos y enteramente justos. Más preciosos que el oro, más que el oro fino; más dulces que la miel de un panal que destila.",
                    la: "Lex Domini immaculata, convertens animas; testimonium Domini fidele, sapientiam praestans parvulis. Iustitiae Domini rectae, laetificantes corda; praeceptum Domini lucidum, illuminans oculos. Timor Domini sanctus, permanens in saeculum saeculi; iudicia Domini vera, iustificata in semetipsa, desiderabilia super aurum et lapidem pretiosum multum, et dulciora super mel et favum.",
                    el: "Ὁ νόμος τοῦ Κυρίου ἄμωμος, ἐπιστρέφων ψυχάς· ἡ μαρτυρία Κυρίου πιστή, σοφίζουσα νήπια· τὰ δικαιώματα Κυρίου εὐθέα, εὐφραίνοντα καρδίαν· ἡ ἐντολὴ Κυρίου τηλαυγής, φωτίζουσα ὀφθαλμούς· ἐπιθυμητὰ ὑπὲρ χρυσίον καὶ λίθον τίμιον πολὺν καὶ γλυκύτερα ὑπὲρ μέλι καὶ κηρίον.",
                },
                TrilingualText {
                    reference: "Salmo 19 (18), 12-15",
                    es: "Aunque tu siervo vigila para guardarlos con cuidado, ¿quién conoce sus faltas? Absuélveme de lo que se me oculta. Preserva además a tu siervo de la arrogancia, para que no me domine: así quedaré libre e inocente de gran pecado. Que te agraden las palabras de mi boca, y llegue a tu presencia el meditar de mi corazón, Señor, roca mía, redentor mío.",
                    la: "Etenim servus tuus custodit ea; in custodiendis illis retributio multa. Delicta quis intelligit? Ab occultis meis munda me, et ab alienis parce servo tuo. Et erunt ut complaceant eloquia oris mei, et meditatio cordis mei in conspectu tuo semper, Domine, adiutor meus et redemptor meus.",
                    el: "Καὶ γὰρ ὁ δοῦλός σου φυλάσσει αὐτά· παραπτώματα τίς συνήσει; ἐκ τῶν κρυφίων μου καθάρισόν με. Καὶ ἔσονται εἰς εὐδοκίαν τὰ λόγια τοῦ στόματός μου καὶ ἡ μελέτη τῆς καρδίας μου ἐνώπιόν σου διὰ παντός, Κύριε βοηθέ μου καὶ λυτρωτά μου.",
                },
            ],
            _ => vec![
                TrilingualText {
                    reference: "Salmo 95 (94), 1-3",
                    es: "Venid, aclamemos al Señor, demos vítores a la Roca que nos salva; entremos a su presencia dándole gracias, aclamándolo con cantos. Porque el Señor es un Dios grande, soberano de todos los dioses.",
                    la: "Venite, exsultemus Domino, iubilemus Deo salutari nostro; praeoccupemus faciem eius in confessione, et in psalmis iubilemus ei. Quoniam Deus magnus Dominus, et Rex magnus super omnes deos.",
                    el: "Δεῦτε ἀγαλλιασώμεθα τῷ Κυρίῳ, ἀλαλάξωμεν τῷ Θεῷ τῷ σωτῆρι ἡμῶν· προφθάσωμεν τὸ πρόσωπον αὐτοῦ ἐν ἐξομολογήσει καὶ ἐν ψαλμοῖς ἀλαλάξωμεν αὐτῷ. Ὅτι Θεὸς μέγας Κύριος καὶ βασιλεὺς μέγας ἐπὶ πάντας τοὺς θεούς.",
                },
                TrilingualText {
                    reference: "Salmo 95 (94), 4-7",
                    es: "Tiene en su mano las simas de la tierra, son suyas las cumbres de los montes. Suyo es el mar, porque él lo hizo, la tierra firme que modelaron sus manos. Entrad, postrémonos por tierra, bendiciendo al Señor, creador nuestro. Porque él es nuestro Dios, y nosotros su pueblo, el rebaño que él guía.",
                    la: "Quia in manu eius sunt omnes fines terrae, et altitudines montium ipsius sunt. Quoniam ipsius est mare, et ipse fecit illud, et siccam manus eius formaverunt. Venite, adoremus et procidamus, et ploremus ante Dominum qui fecit nos: quia ipse est Dominus Deus noster, et nos populus pascuae eius, et oves manus eius.",
                    el: "Ὅτι ἐν τῇ χειρὶ αὐτοῦ τὰ πέρατα τῆς γῆς, καὶ τὰ ὕψη τῶν ὀρέων αὐτοῦ εἰσιν· ὅτι αὐτοῦ ἐστιν ἡ θάλασσα, καὶ αὐτὸς ἐποίησεν αὐτήν. Δεῦτε προσκυνήσωμεν καὶ προσπέσωμεν αὐτῷ, ὅτι αὐτός ἐστιν ὁ Θεὸς ἡμῶν, καὶ ἡμεῖς λαὸς νομῆς αὐτοῦ καὶ πρόβατα χειρὸς αὐτοῦ.",
                },
                TrilingualText {
                    reference: "Salmo 95 (94), 8-11",
                    es: "Ojalá escuchéis hoy su voz: «No endurezcáis el corazón como en Meribá, como el día de Masá en el desierto, cuando vuestros padres me pusieron a prueba y dudaron de mí, aunque habían visto mis obras. Durante cuarenta años aquella generación me repugnó, y dije: Es un pueblo de corazón extraviado, que no reconoce mi camino; por eso he jurado en mi cólera que no entrarán en mi descanso».",
                    la: "Hodie si vocem eius audieritis, nolite obdurare corda vestra, sicut in irritatione, secundum diem tentationis in deserto: ubi tentaverunt me patres vestri, probaverunt et viderunt opera mea. Quadraginta annis offensus fui generationi illi, et dixi: Semper hi errant corde; quibus iuravi in ira mea: Si introibunt in requiem meam.",
                    el: "Σήμερον ἐὰν τῆς φωνῆς αὐτοῦ ἀκούσητε, μὴ σκληρύνητε τὰς καρδίας ὑμῶν ὡς ἐν τῷ παραπικρασμῷ κατὰ τὴν ἡμέραν τοῦ πειρασμοῦ ἐν τῇ ἐρήμῳ, οὗ ἐπείρασάν με οἱ πατέρες ὑμῶν· τεσσαράκοντα ἔτη προσώχθισα τῇ γενεᾷ ἐκείνῃ, ὡς ὤμοσα ἐν τῇ ὀργῇ μου· εἰ εἰσελεύσονται εἰς τὴν κατάπαυσίν μου.",
                },
            ],
        },
        CanonicalHour::Compline => match weekday {
            Weekday::Sun => vec![
                TrilingualText {
                    reference: "Salmo 91 (90), 1-4",
                    es: "Tú que habitas al amparo del Altísimo, que vives a la sombra del Omnipotente, di al Señor: «Refugio mío, alcázar mío, Dios mío, confío en ti». Él te librará de la red del cazador, de la peste funesta. Te cubrirá con sus plumas, bajo sus alas te refugiarás: su brazo es escudo y armadura.",
                    la: "Qui habitat in adiutorio Altissimi, in protectione Dei caeli commorabitur. Dicet Domino: Susceptor meus es tu et refugium meum, Deus meus, sperabo in eum. Quoniam ipse liberabit me de laqueo venantium et a verbo aspero. Scapulis suis obumbrabit tibi, et sub pennis eius sperabis.",
                    el: "Ὁ κατοικῶν ἐν βοηθείᾳ τοῦ Ὑψίστου ἐν σκέπῃ τοῦ Θεοῦ τοῦ οὐρανοῦ αὐλισθήσεται· ἐρεῖ τῷ Κυρίῳ· ἀντιλήπτωρ μου εἶ καὶ καταφυγή μου, ὁ Θεός μου, ἐλπιῶ ἐπ’ αὐτόν· ὅτι αὐτὸς ῥύσεταί σε ἐκ παγίδος θηρευτῶν, ἐν τοῖς μεταφρένοις αὐτοῦ ἐπισκιάσει σοι.",
                },
                TrilingualText {
                    reference: "Salmo 91 (90), 5-10",
                    es: "No temerás el espanto nocturno, ni la flecha que vuela de día, ni la peste que se desliza en las tinieblas, ni la epidemia que devasta a mediodía. Caerán a tu izquierda mil, diez mil a tu derecha; a ti no te alcanzará. Porque hiciste del Señor tu refugio, tomaste al Altísimo por defensa, no se te acercará la desgracia, ni la plaga llegará hasta tu tienda.",
                    la: "Non timebis a timore nocturno, a sagitta volante in die, a negotio perambulante in tenebris, ab incursu et daemonio meridiano. Cadent a latere tuo mille, et decem milia a dextris tuis; ad te autem non appropinquabit. Quoniam tu es, Domine, spes mea: Altissimum posuisti refugium tuum.",
                    el: "Οὐ φοβηθήσῃ ἀπὸ φόβου νυκτερινοῦ, ἀπὸ βέλους πετομένου ἡμέρας, ἀπὸ πράγματος διαπορευομένου ἐν σκότει· πεσεῖται ἐκ τοῦ κλίτους σου χιλιὰς καὶ μυριὰς ἐκ δεξιῶν σου, πρὸς σὲ δὲ οὐκ ἐγγιεῖ.",
                },
                TrilingualText {
                    reference: "Salmo 91 (90), 11-16",
                    es: "Porque a sus ángeles ha dado órdenes para que te guarden en tus caminos; te llevarán en sus palmas, para que tu pie no tropiece en la piedra. «Se puso junto a mí: lo libraré; lo protegeré porque conoce mi nombre; me invocará y lo escucharé. Con él estaré en la tribulación, lo defenderé, lo glorificaré; lo saciaré de largos días y le haré ver mi salvación».",
                    la: "Quoniam angelis suis mandavit de te, ut custodiant te in omnibus viis tuis. In manibus portabunt te, ne forte offendas ad lapidem pedem tuum. Quoniam in me speravit, liberabo eum; protegam eum, quoniam cognovit nomen meum. Clamabit ad me, et ego exaudiam eum; cum ipso sum in tribulatione, eripiam eum et glorificabo eum.",
                    el: "Ὅτι τοῖς ἀγγέλοις αὐτοῦ ἐντελεῖται περὶ σοῦ τοῦ διαφυλάξαι σε ἐν πάσαις ταῖς ὁδοῖς σου· ἐπὶ χειρῶν ἀροῦσίν σε, μήποτε προσκόψῃς πρὸς λίθον τὸν πόδα σου. Ὅτι ἐπ’ ἐμὲ ἤλπισεν, καὶ ῥύσομαι αὐτόν· κεκράξεται πρός με, καὶ εἰσακούσομαι αὐτοῦ, μετ’ αὐτοῦ εἰμι ἐν θλίψει.",
                },
            ],
            Weekday::Mon => vec![
                TrilingualText {
                    reference: "Salmo 86 (85), 1-5",
                    es: "Inclina tu oído, Señor, escúchame, que soy un pobre desamparado; protege mi vida, que soy un fiel tuyo; salva a tu siervo, que confía en ti. Tú eres mi Dios, piedad de mí, Señor, que a ti te estoy llamando todo el día; alegra el alma de tu siervo, pues levanto mi alma hacia ti; porque tú, Señor, eres bueno y clemente, rico en misericordia con los que te invocan.",
                    la: "Inclina, Domine, aurem tuam, et exaudi me, quoniam inops et pauper sum ego. Custodi animam meam, quoniam sanctus sum; salvum fac servum tuum, Deus meus, sperantem in te. Miserere mei, Domine, quoniam ad te clamavi tota die; quoniam tu, Domine, suavis et mitis, et multae misericordiae omnibus invocantibus te.",
                    el: "Κλῖνον, Κύριε, τὸ οὖς σου καὶ ἐπάκουσόν μου, ὅτι πτωχὸς καὶ πένης εἰμὶ ἐγώ· φύλαξον τὴν ψυχήν μου, ὅτι ὅσιός εἰμι· σῶσον τὸν δοῦλόν σου, ὁ Θεός μου, τὸν ἐλπίζοντα ἐπὶ σέ. Ὅτι σύ, Κύριε, χρηστὸς καὶ ἐπιεικὴς καὶ πολυέλεος πᾶσι τοῖς ἐπικαλουμένοις σε.",
                },
                TrilingualText {
                    reference: "Salmo 86 (85), 6-12",
                    es: "Señor, escucha mi oración, atiende a la voz de mi súplica. En el día del peligro te llamo, y tú me escuchas. No tienes igual entre los dioses, Señor, ni hay obras como las tuyas. Todos los pueblos vendrán a postrarse en tu presencia, Señor; bendecirán tu nombre: «Grande eres tú, y haces maravillas; tú eres el único Dios». Enséñame, Señor, tu camino, para que siga tu verdad; mantén mi corazón entero en el temor de tu nombre.",
                    la: "Auribus percipe, Domine, orationem meam, et intende voci deprecationis meae. In die tribulationis meae clamavi ad te, quia exaudisti me. Omnes gentes quascumque fecisti venient, et adorabunt coram te, Domine, et glorificabunt nomen tuum: quoniam magnus es tu, et faciens mirabilia; tu es Deus solus. Deduc me, Domine, in via tua, et ingrediar in veritate tua.",
                    el: "Ἐνώτισαι, Κύριε, τὴν προσευχήν μου καὶ πρόσχες τῇ φωνῇ τῆς δεήσεώς μου. Πάντα τὰ ἔθνη, ὅσα ἐποίησας, ἥξουσιν καὶ προσκυνήσουσιν ἐνώπιόν σου, Κύριε, καὶ δοξάσουσιν τὸ ὄνομά σου· ὅτι μέγας εἶ σὺ καὶ ποιῶν θαυμάσια, σὺ εἶ ὁ Θεὸς μόνος. Ὁδήγησόν με, Κύριε, ἐν τῇ ὁδῷ σου, καὶ πορεύσομαι ἐν τῇ ἀληθείᾳ σου.",
                },
                TrilingualText {
                    reference: "Salmo 86 (85), 13-17",
                    es: "Te alabaré de todo corazón, Dios mío, daré gloria a tu nombre por siempre, por tu gran piedad para conmigo, porque me salvaste del abismo profundo. Pero tú, Señor, Dios clemente y misericordioso, lento a la cólera, rico en piedad y leal, mírame, ten compasión de mí! Da fuerza a tu siervo, salva al hijo de tu esclava; dame una señal propicia, porque tú, Señor, me has ayudado y consolado.",
                    la: "Confitebor tibi, Domine Deus meus, in toto corde meo, et glorificabo nomen tuum in aeternum. Et tu, Domine Deus miserator et misericors, patiens et multae misericordiae et verax, respice in me et miserere mei; da imperium tuum puero tuo, et salvum fac filium ancillae tuae, quoniam tu, Domine, adiuvisti me et consolatus es me.",
                    el: "Ἐξομολογήσομαί σοι, Κύριε ὁ Θεός μου, ἐν ὅλῃ καρδίᾳ μου καὶ δοξάσω τὸ ὄνομά σου εἰς τὸν αἰῶνα. Καὶ σύ, Κύριε ὁ Θεός, οἰκτίρμων καὶ ἐλεήμων, μακρόθυμος καὶ πολυέλεος καὶ ἀληθινός· ἐπίβλεψον ἐπ’ ἐμὲ καὶ ἐλέησόν με, ὅτι σύ, Κύριε, ἐβοήθησάς μοι καὶ παρεκάλεσάς με.",
                },
            ],
            Weekday::Tue => vec![
                TrilingualText {
                    reference: "Salmo 143 (142), 1-4",
                    es: "Señor, escucha mi oración; tú, que eres fiel, atiende a mi súplica; tú, que eres justo, escúchame. No llames a juicio a tu siervo, pues ningún hombre vivo es inocente frente a ti. El enemigo me persigue a muerte, empuja mi vida al sepulcro; mi aliento desfallece, tengo el corazón helado.",
                    la: "Domine, exaudi orationem meam, auribus percipe obsecrationem meam in veritate tua, exaudi me in tua iustitia. Et non intres in iudicium cum servo tuo, quia non iustificabitur in conspectu tuo omnis vivens. Et anxiatus est super me spiritus meus, in me turbatum est cor meum.",
                    el: "Κύριε, εἰσάκουσον τῆς προσευχῆς μου, ἐνώτισαι τὴν δέησίν μου ἐν τῇ ἀληθείᾳ σου· καὶ μὴ εἰσέλθῃς εἰς κρίσιν μετὰ τοῦ δούλου σου, ὅτι οὐ δικαιωθήσεται ἐνώπιόν σου πᾶς ζῶν.",
                },
                TrilingualText {
                    reference: "Salmo 143 (142), 5-8",
                    es: "Recuerdo los tiempos antiguos, medito todas tus acciones, considero las obras de tus manos y extiendo mis brazos hacia ti: tengo sed de ti como tierra reseca. Escúchame en seguida, Señor, que me falta el aliento. En la mañana hazme escuchar tu gracia, ya que confío en ti. Indícame el camino que he de seguir, pues levanto mi alma a ti.",
                    la: "Memor fui dierum antiquorum, meditatus sum in omnibus operibus tuis; expandi manus meas ad te, anima mea sicut terra sine aqua tibi. Velociter exaudi me, Domine; auditam fac mihi mane misericordiam tuam, quia in te speravi; notam fac mihi viam in qua ambulem, quia ad te levavi animam meam.",
                    el: "Ἐμνήσθην ἡμερῶν ἀρχαίων, ἐμελέτησα ἐν πᾶσι τοῖς ἔργοις σου· διεπέτασα τὰς χεῖράς μου πρὸς σέ, ἡ ψυχή μου ὡς γῆ ἄνυδρός σοι. Ἀκουστὸν ποίησόν μοι τὸ πρωῒ τὸ ἔλεός σου, ὅτι ἐπὶ σοὶ ἤλπισα· γνώρισόν μοι, Κύριε, ὁδὸν ἐν ᾗ πορεύσομαι.",
                },
                TrilingualText {
                    reference: "Salmo 143 (142), 9-11",
                    es: "Líbrame del enemigo, Señor, que me refugio en ti. Enséñame a cumplir tu voluntad, ya que tú eres mi Dios. Tu espíritu, que es bueno, me guíe por tierra llana. Por tu nombre, Señor, consérvame vivo; por tu clemencia, sácame de la angustia.",
                    la: "Eripe me de inimicis meis, Domine, ad te confugi. Doce me facere voluntatem tuam, quia Deus meus es tu. Spiritus tuus bonus deducet me in terram rectam; propter nomen tuum, Domine, vivificabis me in aequitate tua.",
                    el: "Ἐξελοῦ με ἐκ τῶν ἐχθρῶν μου, Κύριε, πρὸς σὲ κατέφυγον· δίδαξόν με τοῦ ποιεῖν τὸ θέλημά σου, ὅτι σὺ εἶ ὁ Θεός μου· τὸ πνεῦμά σου τὸ ἀγαθὸν ὁδηγήσει με ἐν γῇ εὐθείᾳ.",
                },
            ],
            Weekday::Wed => vec![
                TrilingualText {
                    reference: "Salmo 31 (30), 2-6",
                    es: "A ti, Señor, me acojo: no quede yo nunca defraudado; tú, que eres justo, ponme a salvo, inclina tu oído hacia mí; ven aprisa a librarme, sé la roca de mi refugio, un baluarte donde me salve. En tus manos encomiendo mi espíritu: tú, el Dios leal, me librarás.",
                    la: "In te, Domine, speravi, non confundar in aeternum; in iustitia tua libera me. Inclina ad me aurem tuam, accelera ut eruas me; esto mihi in Deum protectorem. In manus tuas commendo spiritum meum: redemisti me, Domine Deus veritatis.",
                    el: "Ἐπὶ σοί, Κύριε, ἤλπισα, μὴ καταισχυνθείην εἰς τὸν αἰῶνα· ἐν τῇ δικαιοσύνῃ σου ῥῦσαί με. Εἰς χεῖράς σου παραθήσομαι τὸ πνεῦμά μου· ἐλυτρώσω με, Κύριε ὁ Θεὸς τῆς ἀληθείας.",
                },
                TrilingualText {
                    reference: "Salmo 130 (129), 1-4",
                    es: "Desde lo hondo a ti grito, Señor; Señor, escucha mi voz; estén tus oídos atentos a la voz de mi súplica. Si llevas cuenta de los delitos, Señor, ¿quién podrá resistir? Pero de ti procede el perdón, y así infundes respeto.",
                    la: "De profundis clamavi ad te, Domine; Domine, exaudi vocem meam. Fiant aures tuae intendentes in vocem deprecationis meae. Si iniquitates observaveris, Domine, Domine, quis sustinebit? Quia apud te propitiatio est.",
                    el: "Ἐκ βαθέων ἐκέκραξά σοι, Κύριε· Κύριε, εἰσάκουσον τῆς φωνῆς μου. Ἐὰν ἀνομίας παρατηρήσῃ, Κύριε, Κύριε, τίς ὑποστήσεται; ὅτι παρὰ σοὶ ὁ ἱλασμός ἐστιν.",
                },
                TrilingualText {
                    reference: "Salmo 130 (129), 5-8",
                    es: "Mi alma espera en el Señor, espera en su palabra; mi alma aguarda al Señor, más que el centinela la aurora. Aguarde Israel al Señor, como el centinela la aurora; porque del Señor viene la misericordia, la redención copiosa; y él redimirá a Israel de todos sus delitos.",
                    la: "Sustinuit anima mea in verbo eius; speravit anima mea in Domino. A custodia matutina usque ad noctem speret Israel in Domino; quia apud Dominum misericordia, et copiosa apud eum redemptio.",
                    el: "Ὑπέμεινεν ἡ ψυχή μου εἰς τὸν λόγον αὐτοῦ· ἤλπισεν ἡ ψυχή μου ἐπὶ τὸν Κύριον ἀπὸ φυλακῆς πρωΐας μέχρι νυκτός· ὅτι παρὰ τῷ Κυρίῳ τὸ ἔλεος καὶ πολλὴ παρ’ αὐτῷ λύτρωσις.",
                },
            ],
            Weekday::Thu => vec![
                TrilingualText {
                    reference: "Salmo 16 (15), 1-5",
                    es: "Protégeme, Dios mío, que me refugio en ti; yo digo al Señor: «Tú eres mi bien». Los dioses y señores de la tierra no me satisfacen. El Señor es el lote de mi heredad y mi copa; mi suerte está en tu mano.",
                    la: "Conserva me, Domine, quoniam speravi in te. Dixi Domino: Deus meus es tu, quoniam bonorum meorum non eges. Dominus pars hereditatis meae et calicis mei: tu es qui restitues hereditatem meam mihi.",
                    el: "Φύλαξόν με, Κύριε, ὅτι ἐπὶ σοὶ ἤλπισα· εἶπα τῷ Κυρίῳ· Κύριός μου εἶ σύ. Κύριος ἡ μερὶς τῆς κληρονομίας μου καὶ τοῦ ποτηρίου μου.",
                },
                TrilingualText {
                    reference: "Salmo 16 (15), 6-11",
                    es: "Bendeciré al Señor, que me aconseja, hasta de noche me instruye internamente. Tengo siempre presente al Señor, con él a mi derecha no vacilaré. Por eso se me alegra el corazón, se gozan mis entrañas, y mi carne descansa serena. Porque no me entregarás a la muerte ni dejarás a tu fiel conocer la corrupción. Me enseñarás el sendero de la vida, me saciarás de gozo en tu presencia, de alegría perpetua a tu derecha.",
                    la: "Benedicam Dominum, qui tribuit mihi intellectum; insuper et usque ad noctem increpuerunt me renes mei. Providebam Dominum in conspectu meo semper: quoniam a dextris est mihi, ne commovear. Propter hoc laetatum est cor meum; notas mihi fecisti vias vitae, adimplebis me laetitia cum vultu tuo.",
                    el: "Εὐλογήσω τὸν Κύριον τὸν συνετίσαντά με· προωρώμην τὸν Κύριον ἐνώπιόν μου διὰ παντός, ὅτι ἐκ δεξιῶν μού ἐστιν, ἵνα μὴ σαλευθῶ. Ἐγνώρισάς μοι ὁδοὺς ζωῆς, πληρώσεις με εὐφροσύνης μετὰ τοῦ προσώπου σου.",
                },
            ],
            Weekday::Fri => vec![
                TrilingualText {
                    reference: "Salmo 88 (87), 2-7",
                    es: "Señor, Dios mío, de día te pido auxilio, de noche grito en tu presencia; llegue hasta ti mi súplica, inclina tu oído a mi clamor. Porque mi alma está colmada de desdichas, y mi vida está al borde del abismo; ya me cuentan con los que bajan a la fosa.",
                    la: "Domine, Deus salutis meae, in die clamavi et nocte coram te. Intret in conspectu tuo oratio mea, inclina aurem tuam ad precem meam: quia repleta est malis anima mea, et vita mea inferno appropinquavit.",
                    el: "Κύριε ὁ Θεὸς τῆς σωτηρίας μου, ἡμέρας ἐκέκραξα καὶ ἐν νυκτὶ ἐναντίον σου· εἰσελθέτω ἐνώπιόν σου ἡ προσευχή μου, κλῖνον τὸ οὖς σου εἰς τὴν δέησίν μου.",
                },
                TrilingualText {
                    reference: "Salmo 88 (87), 10-15",
                    es: "Mis ojos se consumen de aflicción; todo el día te estoy llamando, Señor, tendiendo las manos hacia ti. ¿Harás tú maravillas por los muertos? ¿Se alzarán las sombras para darte gracias? Pero yo te pido auxilio, Señor, por la mañana irá a tu encuentro mi súplica.",
                    la: "Oculi mei languerunt prae inopia; clamavi ad te, Domine, tota die, expandi ad te manus meas. Numquid mortuis facies mirabilia? Et ego ad te, Domine, clamavi, et mane oratio mea praeveniet te.",
                    el: "Οἱ ὀφθαλμοί μου ἠσθένησαν ἀπὸ πτωχείας· ἐκέκραξα πρὸς σέ, Κύριε, ὅλην τὴν ἡμέραν, διεπέτασα πρὸς σὲ τὰς χεῖράς μου· κἀγὼ πρὸς σέ, Κύριε, ἐκέκραξα, καὶ τὸ πρωῒ ἡ προσευχή μου προφθάσει σε.",
                },
            ],
            Weekday::Sat => vec![
                TrilingualText {
                    reference: "Salmo 4, 2-5",
                    es: "Escúchame cuando te invoco, Dios, defensor mío; tú que en el aprieto me diste anchura, ten piedad de mí y escucha mi oración. Sabedlo: el Señor hizo milagros en mi favor, y el Señor me escuchará cuando lo invoque. Temblad y no pequéis, reflexionad en el silencio de vuestro lecho.",
                    la: "Cum invocarem, exaudivit me Deus iustitiae meae; in tribulatione dilatasti mihi; miserere mei, et exaudi orationem meam. Scitote quoniam mirificavit Dominus sanctum suum; Dominus exaudiet me cum clamavero ad eum.",
                    el: "Ἐν τῷ ἐπικαλεῖσθαί με εἰσήκουσάς μου, ὁ Θεὸς τῆς δικαιοσύνης μου· ἐν θλίψει ἐπλάτυνάς μοι· οἰκτίρησόν με καὶ εἰσάκουσον τῆς προσευχῆς μου.",
                },
                TrilingualText {
                    reference: "Salmo 4, 6-9",
                    es: "Ofreced sacrificios legítimos y confiad en el Señor. Hay muchos que dicen: «¿Quién nos hará ver la dicha, si la luz de tu rostro ha huido de nosotros?». Pero tú, Señor, has puesto en mi corazón más alegría que si abundaran en trigo y en vino. En paz me acuesto y en seguida me duermo, porque tú solo, Señor, me haces vivir tranquilo.",
                    la: "Sacrificate sacrificium iustitiae, et sperate in Domino. Signatum est super nos lumen vultus tui, Domine; dedisti laetitiam in corde meo. In pace in idipsum dormiam et requiescam, quoniam tu, Domine, singulariter in spe constituisti me.",
                    el: "Θύσατε θυσίαν δικαιοσύνης καὶ ἐλπίσατε ἐπὶ Κύριον· ἐσημειώθη ἐφ’ ἡμᾶς τὸ φῶς τοῦ προσώπου σου, Κύριε. Ἐν εἰρήνῃ ἐπὶ τὸ αὐτὸ κοιμηθήσομαι καὶ ὑπνώσω, ὅτι σύ, Κύριε, κατὰ μόνας ἐπ’ ἐλπίδι κατῴκισάς με.",
                },
                TrilingualText {
                    reference: "Salmo 134 (133), 1-3",
                    es: "Y ahora bendecid al Señor, los siervos del Señor, los que pasáis la noche en la casa del Señor: levantad las manos hacia el santuario y bendecid al Señor. El Señor te bendiga desde Sión, el que hizo cielo y tierra.",
                    la: "Ecce nunc benedicite Dominum, omnes servi Domini, qui statis in domo Domini, in atriis domus Dei nostri. In noctibus extollite manus vestras in sancta, et benedicite Dominum. Benedicat te Dominus ex Sion, qui fecit caelum et terram.",
                    el: "Ἰδοὺ δὴ εὐλογεῖτε τὸν Κύριον, πάντες οἱ δοῦλοι Κυρίου, οἱ ἑστῶτες ἐν οἴκῳ Κυρίου. Ἐν ταῖς νυξὶν ἐπάρατε τὰς χεῖρας ὑμῶν εἰς τὰ ἅγια καὶ εὐλογεῖτε τὸν Κύριον· εὐλογήσαι σε Κύριος ἐκ Σιών, ὁ ποιήσας τὸν οὐρανὸν καὶ τὴν γῆν.",
                },
            ],
        },
        CanonicalHour::Lauds => match weekday {
            Weekday::Sun | Weekday::Tue => vec![
                TrilingualText {
                    reference: "Salmo 63 (62), 2-5",
                    es: "Oh Dios, tú eres mi Dios, por ti madrugo, mi alma está sedienta de ti; mi carne tiene ansia de ti, como tierra reseca, agostada, sin agua. ¡Cómo te contemplaba en el santuario viendo tu fuerza y tu gloria! Tu gracia vale más que la vida, te alabarán mis labios. Toda mi vida te bendeciré y alzaré las manos invocándote.",
                    la: "Deus, Deus meus, ad te de luce vigilo. Sitivit in te anima mea, quam multipliciter tibi caro mea, in terra deserta et invia et inaquosa. Quoniam melior est misericordia tua super vitas, labia mea laudabunt te; sic benedicam te in vita mea, et in nomine tuo levabo manus meas.",
                    el: "Ὁ Θεός, ὁ Θεός μου, πρὸς σὲ ὀρθρίζω· ἐδίψησέν σοι ἡ ψυχή μου, ποσαπλῶς σοι ἡ σάρξ μου ἐν γῇ ἐρήμῳ καὶ ἀβάτῳ καὶ ἀνύδρῳ. Ὅτι κρεῖσσον τὸ ἔλεός σου ὑπὲρ ζωάς· τὰ χείλη μου ἐπαινέσουσίν σε.",
                },
                TrilingualText {
                    reference: "Salmo 63 (62), 6-9",
                    es: "Me saciaré como de enjundia y de manteca, y mis labios te alabarán jubilosos. En el lecho me acuerdo de ti y velando medito en ti, porque fuiste mi auxilio, y a la sombra de tus alas canto con júbilo; mi alma está unida a ti, y tu diestra me sostiene.",
                    la: "Sicut adipe et pinguedine repleatur anima mea, et labiis exsultationis laudabit os meum. Si memor fui tui super stratum meum, in matutinis meditabor in te: quia fuisti adiutor meus, et in velamento alarum tuarum exsultabo. Adhaesit anima mea post te: me suscepit dextera tua.",
                    el: "Ὡς ἐκ στέατος καὶ πιότητος ἐμπλησθείη ἡ ψυχή μου· εἰ ἐμνημόνευόν σου ἐπὶ τῆς στρωμνῆς μου, ἐν τοῖς ὄρθροις ἐμελέτων εἰς σέ, ὅτι ἐγενήθης βοηθός μου, καὶ ἐν τῇ σκέπῃ τῶν πτερύγων σου ἀγαλλιάσομαι.",
                },
            ],
            Weekday::Fri => vec![
                TrilingualText {
                    reference: "Salmo 51 (50), 3-8",
                    es: "Misericordia, Dios mío, por tu bondad, por tu inmensa compasión borra mi culpa; lava del todo mi delito, limpia mi pecado. Pues yo reconozco mi culpa, tengo siempre presente mi pecado: contra ti, contra ti solo pequé, cometí la maldad que aborreces.",
                    la: "Miserere mei, Deus, secundum magnam misericordiam tuam; et secundum multitudinem miserationum tuarum dele iniquitatem meam. Amplius lava me ab iniquitate mea, et a peccato meo munda me. Quoniam iniquitatem meam ego cognosco, et peccatum meum contra me est semper.",
                    el: "Ἐλέησόν με, ὁ Θεός, κατὰ τὸ μέγα ἔλεός σου καὶ κατὰ τὸ πλῆθος τῶν οἰκτιρμῶν σου ἐξάλειψον τὸ ἀνόμημά μου· ἐπὶ πλεῖον πλῦνόν με ἀπὸ τῆς ἀνομίας μου καὶ ἀπὸ τῆς ἁμαρτίας μου καθάρισόν με.",
                },
                TrilingualText {
                    reference: "Salmo 51 (50), 9-14",
                    es: "Rocíame con el hisopo: quedaré limpio; lávame: quedaré más blanco que la nieve. Aparta de mi pecado tu vista, borra en mí toda culpa. Oh Dios, crea en mí un corazón puro, renuévame por dentro con espíritu firme; no me arrojes lejos de tu rostro, no me quites tu santo espíritu. Devuélveme la alegría de tu salvación, afiánzame con espíritu generoso.",
                    la: "Asperges me hyssopo, et mundabor; lavabis me, et super nivem dealbabor. Cor mundum crea in me, Deus, et spiritum rectum innova in visceribus meis. Ne proicias me a facie tua, et spiritum sanctum tuum ne auferas a me. Redde mihi laetitiam salutaris tui, et spiritu principali confirma me.",
                    el: "Ῥαντιεῖς με ὑσσώπῳ, καὶ καθαρισθήσομαι· πλυνεῖς με, καὶ ὑπὲρ χιόνα λευκανθήσομαι. Καρδίαν καθαρὰν κτίσον ἐν ἐμοί, ὁ Θεός, καὶ πνεῦμα εὐθὲς ἐγκαίνισον ἐν τοῖς ἐγκάτοις μου· μὴ ἀπορρίψῃς με ἀπὸ τοῦ προσώπου σου, καὶ τὸ πνεῦμά σου τὸ ἅγιον μὴ ἀντανέλῃς ἀπ’ ἐμοῦ.",
                },
                TrilingualText {
                    reference: "Salmo 51 (50), 17-19",
                    es: "Señor, me abrirás los labios, y mi boca proclamará tu alabanza. Los sacrificios no te satisfacen; si te ofreciera un holocausto, no lo querrías. Mi sacrificio es un espíritu quebrantado: un corazón quebrantado y humillado tú no lo desprecias.",
                    la: "Domine, labia mea aperies, et os meum annuntiabit laudem tuam. Sacrificium Deo spiritus contribulatus; cor contritum et humiliatum, Deus, non despicies.",
                    el: "Κύριε, τὰ χείλη μου ἀνοίξεις, καὶ τὸ στόμα μου ἀναγγελεῖ τὴν αἴνεσίν σου. Θυσία τῷ Θεῷ πνεῦμα συντετριμμένον· καρδίαν συντετριμμένην καὶ τεταπεινωμένην ὁ Θεὸς οὐκ ἐξουδενώσει.",
                },
            ],
            Weekday::Sat => vec![
                TrilingualText {
                    reference: "Salmo 150, 1-3",
                    es: "Alabad al Señor en su templo, alabadlo en su fuerte firmamento. Alabadlo por sus obras magníficas, alabadlo por su inmensa grandeza. Alabadlo tocando trompetas, alabadlo con arpas y cítaras.",
                    la: "Laudate Dominum in sanctis eius; laudate eum in firmamento virtutis eius. Laudate eum in virtutibus eius; laudate eum secundum multitudinem magnitudinis eius. Laudate eum in sono tubae; laudate eum in psalterio et cithara.",
                    el: "Αἰνεῖτε τὸν Θεὸν ἐν τοῖς ἁγίοις αὐτοῦ, αἰνεῖτε αὐτὸν ἐν στερεώματι δυνάμεως αὐτοῦ· αἰνεῖτε αὐτὸν ἐπὶ ταῖς δυναστείαις αὐτοῦ, αἰνεῖτε αὐτὸν ἐν ἤχῳ σάλπιγγος, αἰνεῖτε αὐτὸν ἐν ψαλτηρίῳ καὶ κιθάρᾳ.",
                },
                TrilingualText {
                    reference: "Salmo 150, 4-6",
                    es: "Alabadlo con tambores y danzas, alabadlo con trompas y flautas; alabadlo con platillos sonoros, alabadlo con platillos vibrantes. Todo ser que alienta alabe al Señor. ¡Aleluya!",
                    la: "Laudate eum in tympano et choro; laudate eum in chordis et organo. Laudate eum in cymbalis benesonantibus; laudate eum in cymbalis iubilationis. Omnis spiritus laudet Dominum. Alleluia.",
                    el: "Αἰνεῖτε αὐτὸν ἐν τυμπάνῳ καὶ χορῷ, αἰνεῖτε αὐτὸν ἐν χορδαῖς καὶ ὀργάνῳ· αἰνεῖτε αὐτὸν ἐν κυμβάλοις εὐήχοις, αἰνεῖτε αὐτὸν ἐν κυμβάλοις ἀλαλαγμοῦ· πᾶσα πνοὴ αἰνεσάτω τὸν Κύριον. Ἀλληλούια.",
                },
            ],
            _ => vec![
                TrilingualText {
                    reference: "Salmo 100 (99), 1-3",
                    es: "Aclama al Señor, tierra entera, servid al Señor con alegría, entrad en su presencia con vítores. Sabed que el Señor es Dios: que él nos hizo y somos suyos, su pueblo y ovejas de su rebaño.",
                    la: "Iubilate Deo, omnis terra, servite Domino in laetitia; introite in conspectu eius in exsultatione. Scitote quoniam Dominus ipse est Deus; ipse fecit nos, et non ipsi nos: populus eius et oves pascuae eius.",
                    el: "Ἀλαλάξατε τῷ Θεῷ, πᾶσα ἡ γῆ, δουλεύσατε τῷ Κυρίῳ ἐν εὐφροσύνῃ· γνῶτε ὅτι Κύριος αὐτός ἐστιν ὁ Θεός, αὐτὸς ἐποίησεν ἡμᾶς καὶ οὐχ ἡμεῖς, λαὸς αὐτοῦ καὶ πρόβατα τῆς νομῆς αὐτοῦ.",
                },
                TrilingualText {
                    reference: "Salmo 100 (99), 4-5",
                    es: "Entrad por sus puertas con acción de gracias, por sus atrios con himnos, dándole gracias y bendiciendo su nombre: «El Señor es bueno, su misericordia es eterna, su fidelidad por todas las edades».",
                    la: "Introite portas eius in confessione, atria eius in hymnis: confitemini illi, laudate nomen eius. Quoniam suavis est Dominus, in aeternum misericordia eius, et usque in generationem et generationem veritas eius.",
                    el: "Εἰσέλθατε εἰς τὰς πύλας αὐτοῦ ἐν ἐξομολογήσει, τὰς αὐλὰς αὐτοῦ ἐν ὕμνοις· ὅτι χρηστὸς Κύριος, εἰς τὸν αἰῶνα τὸ ἔλεος αὐτοῦ καὶ ἕως γενεᾶς καὶ γενεᾶς ἡ ἀλήθεια αὐτοῦ.",
                },
            ],
        },
        CanonicalHour::Vespers => match weekday {
            Weekday::Mon | Weekday::Thu => vec![
                TrilingualText {
                    reference: "Salmo 141 (140), 1-4",
                    es: "Señor, te estoy llamando, ven deprisa, escucha mi voz cuando te llamo. Suba mi oración como incienso en tu presencia, el alzar de mis manos como ofrenda de la tarde. Coloca, Señor, una guardia en mi boca, un centinela a la puerta de mis labios; no dejes inclinarse mi corazón a la maldad.",
                    la: "Domine, clamavi ad te, exaudi me; intende voci meae, cum clamavero ad te. Dirigatur oratio mea sicut incensum in conspectu tuo, elevatio manuum mearum sacrificium vespertinum. Pone, Domine, custodiam ori meo, et ostium circumstantiae labiis meis.",
                    el: "Κύριε, ἐκέκραξα πρὸς σέ, εἰσάκουσόν μου· κατευθυνθήτω ἡ προσευχή μου ὡς θυμίαμα ἐνώπιόν σου, ἔπαρσις τῶν χειρῶν μου θυσία ἑσπερινή. Θοῦ, Κύριε, φυλακὴν τῷ στόματί μου καὶ θύραν περιοχῆς περὶ τὰ χείλη μου.",
                },
                TrilingualText {
                    reference: "Salmo 141 (140), 5-9",
                    es: "Que el justo me golpee, será un favor; que me corrija, será ungüento en mi cabeza. A ti, Señor, mi dueño, se vuelven mis ojos; en ti me refugio, no me dejes indefenso; guárdame del lazo que me han tendido, de la trampa de los malhechores.",
                    la: "Corripiet me iustus in misericordia et increpabit me. Quia ad te, Domine, Domine, oculi mei; in te speravi, non auferas animam meam. Custodi me a laqueo quem statuerunt mihi.",
                    el: "Παιδεύσει με δίκαιος ἐν ἐλέει καὶ ἐλέγξει με· ὅτι πρὸς σέ, Κύριε, Κύριε, οἱ ὀφθαλμοί μου, ἐπὶ σοὶ ἤλπισα, μὴ ἀντανέλῃς τὴν ψυχήν μου· φύλαξόν με ἀπὸ παγίδος ἧς συνεστήσαντό μοι.",
                },
            ],
            Weekday::Sun => vec![
                TrilingualText {
                    reference: "Salmo 110 (109), 1-4",
                    es: "Oráculo del Señor a mi Señor: «Siéntate a mi derecha, y haré de tus enemigos estrado de tus pies». Desde Sión extenderá el Señor el poder de tu cetro: somete en la batalla a tus enemigos. El Señor lo ha jurado y no se arrepiente: «Tú eres sacerdote eterno según el rito de Melquisedec».",
                    la: "Dixit Dominus Domino meo: Sede a dextris meis, donec ponam inimicos tuos scabellum pedum tuorum. Virgam virtutis tuae emittet Dominus ex Sion. Iuravit Dominus et non paenitebit eum: Tu es sacerdos in aeternum secundum ordinem Melchisedech.",
                    el: "Εἶπεν ὁ Κύριος τῷ κυρίῳ μου· κάθου ἐκ δεξιῶν μου, ἕως ἂν θῶ τοὺς ἐχθρούς σου ὑποπόδιον τῶν ποδῶν σου. Ὤμοσεν Κύριος καὶ οὐ μεταμεληθήσεται· σὺ εἶ ἱερεὺς εἰς τὸν αἰῶνα κατὰ τὴν τάξιν Μελχισεδέκ.",
                },
                TrilingualText {
                    reference: "Salmo 110 (109), 5-7",
                    es: "El Señor a tu derecha, el día de su ira, quebrantará a los reyes. En su camino beberá del torrente, por eso levantará la cabeza.",
                    la: "Dominus a dextris tuis confregit in die irae suae reges. De torrente in via bibet; propterea exaltabit caput.",
                    el: "Κύριος ἐκ δεξιῶν σου συνέθλασεν ἐν ἡμέρᾳ ὀργῆς αὐτοῦ βασιλεῖς· ἐκ χειμάρρου ἐν ὁδῷ πίεται· διὰ τοῦτο ὑψώσει κεφαλήν.",
                },
            ],
            Weekday::Wed | Weekday::Fri => vec![
                TrilingualText {
                    reference: "Salmo 139 (138), 1-6",
                    es: "Señor, tú me sondeas y me conoces; me conoces cuando me siento o me levanto, de lejos penetras mis pensamientos; distingues mi camino y mi descanso, todas mis sendas te son familiares. No ha llegado la palabra a mi lengua, y ya, Señor, te la sabes toda.",
                    la: "Domine, probasti me et cognovisti me; tu cognovisti sessionem meam et resurrectionem meam. Intellexisti cogitationes meas de longe; semitam meam et funiculum meum investigasti. Ecce, Domine, tu cognovisti omnia.",
                    el: "Κύριε, ἐδοκίμασάς με καὶ ἔγνως με· σὺ ἔγνως τὴν καθέδραν μου καὶ τὴν ἔγερσίν μου, σὺ συνῆκας τοὺς διαλογισμούς μου ἀπὸ μακρόθεν.",
                },
                TrilingualText {
                    reference: "Salmo 139 (138), 7-12",
                    es: "¿Adónde iré lejos de tu aliento, adónde escaparé de tu mirada? Si escalo el cielo, allí estás tú; si me acuesto en el abismo, allí te encuentro; si vuelo hasta el margen de la aurora, si emigro hasta el confín del mar, allí me alcanzará tu izquierda, me agarrará tu derecha. Ni la tiniebla es oscura para ti: la noche es clara como el día.",
                    la: "Quo ibo a spiritu tuo, et quo a facie tua fugiam? Si ascendero in caelum, tu illic es; si descendero in infernum, ades. Si sumpsero pennas meas diluculo et habitavero in extremis maris, etenim illuc manus tua deducet me. Quia tenebrae non obscurabuntur a te, et nox sicut dies illuminabitur.",
                    el: "Ποῦ πορευθῶ ἀπὸ τοῦ πνεύματός σου καὶ ἀπὸ τοῦ προσώπου σου ποῦ φύγω; ἐὰν ἀναβῶ εἰς τὸν οὐρανόν, σὺ εἶ ἐκεῖ· ἐὰν καταβῶ εἰς τὸν ᾅδην, πάρει· ὅτι σκότος οὐ σκοτισθήσεται ἀπὸ σοῦ, καὶ νὺξ ὡς ἡμέρα φωτισθήσεται.",
                },
                TrilingualText {
                    reference: "Salmo 139 (138), 13-16 · 23-24",
                    es: "Tú has creado mis entrañas, me has tejido en el seno materno. Te doy gracias porque me has escogido portentosamente. Señor, sondéame y conoce mi corazón, ponme a prueba y conoce mis sentimientos, mira si mi camino se desvía, guíame por el camino eterno.",
                    la: "Quia tu possedisti renes meos; suscepisti me de utero matris meae. Confitebor tibi quia terribiliter magnificatus es. Proba me, Deus, et scito cor meum; et deduc me in via aeterna.",
                    el: "Ὅτι σὺ ἐκτήσω τοὺς νεφρούς μου, ἀντελάβου μου ἐκ γαστρὸς μητρός μου· δοκίμασόν με, ὁ Θεός, καὶ γνῶθι τὴν καρδίαν μου, καὶ ὁδήγησόν με ἐν ὁδῷ αἰωνίᾳ.",
                },
            ],
            _ => vec![
                TrilingualText {
                    reference: "Salmo 42 (41), 2-6",
                    es: "Como busca la cierva corrientes de agua, así mi alma te busca a ti, Dios mío; tiene sed de Dios, del Dios vivo: ¿cuándo entraré a ver el rostro de Dios? ¿Por qué te acongojas, alma mía, por qué te me turbas? Espera en Dios, que volverás a alabarlo: «Salud de mi rostro, Dios mío».",
                    la: "Quemadmodum desiderat cervus ad fontes aquarum, ita desiderat anima mea ad te, Deus. Sitivit anima mea ad Deum fortem vivum: quando veniam et apparebo ante faciem Dei? Quare tristis es, anima mea, et quare conturbas me? Spera in Deo, quoniam adhuc confitebor illi: salutare vultus mei, et Deus meus.",
                    el: "Ὃν τρόπον ἐπιποθεῖ ἡ ἔλαφος ἐπὶ τὰς πηγὰς τῶν ὑδάτων, οὕτως ἐπιποθεῖ ἡ ψυχή μου πρὸς σέ, ὁ Θεός· ἐδίψησεν ἡ ψυχή μου πρὸς τὸν Θεὸν τὸν ζῶντα. Ἵνα τί περίλυπος εἶ, ψυχή μου; ἔλπισον ἐπὶ τὸν Θεόν, ὅτι ἐξομολογήσομαι αὐτῷ· σωτήριον τοῦ προσώπου μου ὁ Θεός μου.",
                },
                TrilingualText {
                    reference: "Salmo 42 (41), 8-12",
                    es: "Una sima grita a otra sima con voz de cascadas: tus torrentes y tus olas me han arrollado. De día el Señor me hará misericordia, de noche cantaré la alabanza del Dios de mi vida. ¿Por qué te acongojas, alma mía, por qué te me turbas? Espera en Dios, que volverás a alabarlo: «Salud de mi rostro, Dios mío».",
                    la: "Abyssus abyssum invocat in voce cataractarum tuarum; omnia excelsa tua et fluctus tui super me transierunt. In die mandavit Dominus misericordiam suam, et nocte canticum eius. Spera in Deo, quoniam adhuc confitebor illi.",
                    el: "Ἄβυσσος ἄβυσσον ἐπικαλεῖται εἰς φωνὴν τῶν καταρρακτῶν σου· ἡμέρας ἐντελεῖται Κύριος τὸ ἔλεος αὐτοῦ καὶ νυκτὸς ᾠδὴν αὐτοῦ· ἔλπισον ἐπὶ τὸν Θεόν, ὅτι ἐξομολογήσομαι αὐτῷ.",
                },
            ],
        },
        CanonicalHour::Terce | CanonicalHour::Sext | CanonicalHour::None => {
            let slot = (weekday.num_days_from_monday() + psalter_week as u32) % 4;
            match slot {
                0 => vec![
                    TrilingualText {
                        reference: "Salmo 119 (118), 105-108",
                        es: "Lámpara es tu palabra para mis pasos, luz en mi sendero; lo juro y lo cumpliré: guardaré tus justos mandamientos. ¡Estoy tan afligido! Señor, dame vida según tu promesa. Acepta, Señor, los votos que pronuncio, enséñame tus mandatos.",
                        la: "Lucerna pedibus meis verbum tuum, et lumen semitis meis. Iuravi et statui custodire iudicia iustitiae tuae. Humiliatus sum usquequaque, Domine: vivifica me secundum verbum tuum. Voluntaria oris mei beneplacita fac, Domine, et iudicia tua doce me.",
                        el: "Λύχνος τοῖς ποσίν μου ὁ νόμος σου καὶ φῶς ταῖς τρίβοις μου· ὀμώμοκα καὶ ἔστησα τοῦ φυλάξασθαι τὰ κρίματα τῆς δικαιοσύνης σου· ἐταπεινώθην ἕως σφόδρα, Κύριε, ζῆσόν με κατὰ τὸν λόγον σου.",
                    },
                    TrilingualText {
                        reference: "Salmo 119 (118), 109-112",
                        es: "Mi vida está siempre en peligro, pero no olvido tu voluntad; los malvados me tendieron un lazo, pero no me desvié de tus decretos. Tus preceptos son mi herencia perpetua, la alegría de mi corazón; inclino mi corazón a cumplir tus leyes, siempre y cabalmente.",
                        la: "Anima mea in manibus meis semper, et legem tuam non sum oblitus. Hereditate acquisivi testimonia tua in aeternum, quia exsultatio cordis mei sunt. Inclinavi cor meum ad faciendas iustificationes tuas in aeternum.",
                        el: "Ἡ ψυχή μου ἐν ταῖς χερσί σου διὰ παντός, καὶ τοῦ νόμου σου οὐκ ἐπελαθόμην· ἐκληρονόμησα τὰ μαρτύριά σου εἰς τὸν αἰῶνα, ὅτι ἀγαλλίαμα τῆς καρδίας μού εἰσιν.",
                    },
                ],
                1 => vec![
                    TrilingualText {
                        reference: "Salmo 121 (120), 1-4",
                        es: "Levanto mis ojos a los montes: ¿de dónde me vendrá el auxilio? El auxilio me viene del Señor, que hizo el cielo y la tierra. No permitirá que resbale tu pie, tu guardián no duerme; no duerme ni reposa el guardián de Israel.",
                        la: "Levavi oculos meos in montes, unde veniet auxilium mihi. Auxilium meum a Domino, qui fecit caelum et terram. Non det in commotionem pedem tuum, neque dormitet qui custodit te. Ecce non dormitabit neque dormiet qui custodit Israel.",
                        el: "Ἦρα τοὺς ὀφθαλμούς μου εἰς τὰ ὄρη, ὅθεν ἥξει ἡ βοήθειά μου· ἡ βοήθειά μου παρὰ Κυρίου τοῦ ποιήσαντος τὸν οὐρανὸν καὶ τὴν γῆν. Ἰδοὺ οὐ νυστάξει οὐδὲ ὑπνώσει ὁ φυλάσσων τὸν Ἰσραήλ.",
                    },
                    TrilingualText {
                        reference: "Salmo 121 (120), 5-8",
                        es: "El Señor te guarda a su sombra, está a tu derecha; de día el sol no te hará daño, ni la luna de noche. El Señor te guarda de todo mal, él guarda tu alma; el Señor guarda tus entradas y salidas, ahora y por siempre.",
                        la: "Dominus custodit te, Dominus protectio tua super manum dexteram tuam. Per diem sol non uret te, neque luna per noctem. Dominus custodit te ab omni malo: custodiat animam tuam Dominus. Dominus custodiat introitum tuum et exitum tuum, ex hoc nunc et usque in saeculum.",
                        el: "Κύριος φυλάξει σε, Κύριος σκέπη σου ἐπὶ χεῖρα δεξιάν σου· ἡμέρας ὁ ἥλιος οὐ συγκαύσει σε οὐδὲ ἡ σελήνη τὴν νύκτα. Κύριος φυλάξει τὴν εἴσοδόν σου καὶ τὴν ἔξοδόν σου ἀπὸ τοῦ νῦν καὶ ἕως τοῦ αἰῶνος.",
                    },
                ],
                2 => vec![
                    TrilingualText {
                        reference: "Salmo 23 (22), 1-3",
                        es: "El Señor es mi pastor, nada me falta: en verdes praderas me hace recostar; me conduce hacia fuentes tranquilas y repara mis fuerzas; me guía por el sendero justo, por el honor de su nombre.",
                        la: "Dominus regit me, et nihil mihi deerit: in loco pascuae ibi me collocavit. Super aquam refectionis educavit me; animam meam convertit. Deduxit me super semitas iustitiae propter nomen suum.",
                        el: "Κύριος ποιμαίνει με καὶ οὐδέν με ὑστερήσει· εἰς τόπον χλόης, ἐκεῖ με κατεσκήνωσεν, ἐπὶ ὕδατος ἀναπαύσεως ἐξέθρεψέν με, τὴν ψυχήν μου ἐπέστρεψεν, ὡδήγησέν με ἐπὶ τρίβους δικαιοσύνης ἕνεκεν τοῦ ὀνόματος αὐτοῦ.",
                    },
                    TrilingualText {
                        reference: "Salmo 23 (22), 4-6",
                        es: "Aunque camine por cañadas oscuras, nada temo, porque tú vas conmigo: tu vara y tu cayado me sosiegan. Preparas una mesa ante mí, enfrente de mis enemigos; me unges la cabeza con perfume, y mi copa rebosa. Tu bondad y tu misericordia me acompañan todos los días de mi vida, y habitaré en la casa del Señor por años sin término.",
                        la: "Nam et si ambulavero in medio umbrae mortis, non timebo mala, quoniam tu mecum es; virga tua et baculus tuus, ipsa me consolata sunt. Parasti in conspectu meo mensam; et misericordia tua subsequetur me omnibus diebus vitae meae, et ut inhabitem in domo Domini in longitudinem dierum.",
                        el: "Ἐὰν γὰρ καὶ πορευθῶ ἐν μέσῳ σκιᾶς θανάτου, οὐ φοβηθήσομαι κακά, ὅτι σὺ μετ’ ἐμοῦ εἶ· ἡ ῥάβδος σου καὶ ἡ βακτηρία σου, αὗταί με παρεκάλεσαν. Καὶ τὸ ἔλεός σου καταδιώξεταί με πάσας τὰς ἡμέρας τῆς ζωῆς μου.",
                    },
                ],
                _ => vec![
                    TrilingualText {
                        reference: "Salmo 27 (26), 1-4",
                        es: "El Señor es mi luz y mi salvación, ¿a quién temeré? El Señor es la defensa de mi vida, ¿quién me hará temblar? Una cosa pido al Señor, eso buscaré: habitar en la casa del Señor por los días de mi vida; gozar de la dulzura del Señor, contemplando su templo.",
                        la: "Dominus illuminatio mea et salus mea, quem timebo? Dominus protector vitae meae, a quo trepidabo? Unam petii a Domino, hanc requiram, ut inhabitem in domo Domini omnibus diebus vitae meae, ut videam voluptatem Domini et visitem templum eius.",
                        el: "Κύριος φωτισμός μου καὶ σωτήρ μου, τίνα φοβηθήσομαι; Κύριος ὑπερασπιστὴς τῆς ζωῆς μου, ἀπὸ τίνος δειλιάσω; μίαν ᾐτησάμην παρὰ Κυρίου, ταύτην ἐκζητήσω, τοῦ κατοικεῖν με ἐν οἴκῳ Κυρίου πάσας τὰς ἡμέρας τῆς ζωῆς μου.",
                    },
                    TrilingualText {
                        reference: "Salmo 27 (26), 7-14",
                        es: "Escúchame, Señor, que te llamo; ten piedad, respóndeme. Oigo en mi corazón: «Buscad mi rostro». Tu rostro buscaré, Señor, no me escondas tu rostro. Espero gozar de la dicha del Señor en el país de la vida. Espera en el Señor, sé valiente, ten ánimo, espera en el Señor.",
                        la: "Exaudi, Domine, vocem meam, qua clamavi ad te; miserere mei, et exaudi me. Tibi dixit cor meum: Exquisivit te facies mea; faciem tuam, Domine, requiram. Credo videre bona Domini in terra viventium. Exspecta Dominum, viriliter age, et confortetur cor tuum, et sustine Dominum.",
                        el: "Εἰσάκουσον, Κύριε, τῆς φωνῆς μου, ἧς ἐκέκραξα· ἐλέησόν με καὶ εἰσάκουσόν μου· τὸ πρόσωπόν σου, Κύριε, ζητήσω. Πιστεύω τοῦ ἰδεῖν τὰ ἀγαθὰ Κυρίου ἐν γῇ ζώντων· ὑπόμεινον τὸν Κύριον, ἀνδρίζου καὶ κραταιούσθω ἡ καρδία σου.",
                    },
                ],
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn easter_dates_are_exact() {
        assert_eq!(easter_date(2025), NaiveDate::from_ymd_opt(2025, 4, 20).unwrap());
        assert_eq!(easter_date(2026), NaiveDate::from_ymd_opt(2026, 4, 5).unwrap());
        assert_eq!(easter_date(2027), NaiveDate::from_ymd_opt(2027, 3, 28).unwrap());
    }

    #[test]
    fn liturgy_dec_21_2026_trilingual_and_sanctoral() {
        let cfg = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config.toml");
        let date = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let langs = vec!["la".to_string(), "el".to_string(), "es".to_string()];

        let hours = compute_for_datetime(&cfg, "Horas", "hours", None, &langs, date, 23);
        assert_eq!(hours.accent_color.as_deref(), Some("#a855f7"));
        for item in &hours.items {
            println!("[HOURS][{}] {}", item.source_name, item.title);
        }

        let sanctoral = compute_for_datetime(&cfg, "Santoral", "sanctoral", None, &langs, date, 23);
        for item in &sanctoral.items {
            println!("[SANCT][{}] {}", item.source_name, item.title);
        }
        assert!(sanctoral
            .items
            .iter()
            .any(|i| i.title.contains("Pedro Canisio")));

        // Verificar que data/salterio.json tiene los 150 salmos y produce idéntico número
        // de bloques cortos en LA, ES y EL para sincronización exacta en sync_group
        let psalter = load_psalter_json(&cfg).expect("data/salterio.json debe cargar");
        assert_eq!(psalter.len(), 150);

        let dec22 = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let h_la = compute_for_datetime(&cfg, "Horas", "hours", None, &["la".into()], dec22, 1);
        let h_es = compute_for_datetime(&cfg, "Horas", "hours", None, &["es".into()], dec22, 1);
        let h_el = compute_for_datetime(&cfg, "Horas", "hours", None, &["el".into()], dec22, 1);
        assert_eq!(h_la.items.len(), h_es.items.len());
        assert_eq!(h_es.items.len(), h_el.items.len());
        println!(
            "Oficio de Lectura 22-dic-2026: {} bloques sincronizados (LA == ES == EL)",
            h_es.items.len()
        );
        for item in h_es.items.iter().take(6) {
            println!("  [ES][{}] {}", item.source_name, item.title);
        }
    }
}
