use crate::config::LocationConfig;
use crate::sources::TickerItem;
use chrono::{Datelike, Local, TimeZone, Utc};

const SYNODIC_MONTH: f64 = 29.530_588_853;
const TROPICAL_YEAR: f64 = 365.242_19;

const ZODIAC: [&str; 12] = [
    "Aries",
    "Tauro",
    "Géminis",
    "Cáncer",
    "Leo",
    "Virgo",
    "Libra",
    "Escorpio",
    "Sagitario",
    "Capricornio",
    "Acuario",
    "Piscis",
];

/// Genera los ítems del ciclo astronómico actual 100% offline (algoritmos de Meeus / JPL J2000).
pub fn compute(
    custom_name: &str,
    requested_items: &[String],
    location: Option<&LocationConfig>,
) -> Vec<TickerItem> {
    let now_utc = Utc::now();
    let now_local = Local::now();
    let jd = jd_from_utc(now_utc);
    let offset_mins = now_local.offset().local_minus_utc() as f64 / 60.0;

    let sun = solar_position(jd);
    let moon = lunar_position(jd, sun.lon);

    let default_badge = custom_name.trim();
    let mut out = Vec::new();

    for key in requested_items {
        match key.trim().to_lowercase().as_str() {
            "sol" | "sun" => {
                let badge = pick_badge(default_badge, "☉ Sol");
                let (sign, deg) = ecliptic_sign(sun.lon);
                let title = if let Some(loc) = location {
                    let (alt, az) = equatorial_to_horizontal(jd, sun.ra, sun.dec, loc.lat, loc.lon);
                    let state = solar_day_state(alt);
                    let sun_times = compute_sunrise_sunset(jd, loc.lat, loc.lon, offset_mins);
                    let place = loc
                        .name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|n| format!(" ({n})"))
                        .unwrap_or_default();
                    format!(
                        "☉ Sol en {sign} {deg:.0}° · Alt {alt:+.1}° {card} ({state}){place} · {sun_times}",
                        card = azimuth_to_cardinal(az),
                    )
                } else {
                    format!(
                        "☉ Sol en {sign} {deg:.1}° (eclíptica λ={:.1}°, δ={:+.1}°)",
                        sun.lon, sun.dec
                    )
                };
                out.push(TickerItem {
                    title,
                    url: None,
                    source_name: badge,
                });
            }
            "luna" | "moon" => {
                let badge = pick_badge(default_badge, "☽ Luna");
                let (sign, deg) = ecliptic_sign(moon.lon);
                let (sym, phase_name) = lunar_phase_info(moon.phase_angle);
                let days_to_full = norm360(180.0 - moon.phase_angle) / 360.0 * SYNODIC_MONTH;
                let days_to_new = norm360(360.0 - moon.phase_angle) / 360.0 * SYNODIC_MONTH;
                let next_event = if days_to_full <= days_to_new {
                    format!("próxima Luna llena en {:.1} d", days_to_full)
                } else {
                    format!("próxima Luna nueva en {:.1} d", days_to_new)
                };

                let local_part = if let Some(loc) = location {
                    let (alt, az) =
                        equatorial_to_horizontal(jd, moon.ra, moon.dec, loc.lat, loc.lon);
                    let horizon = if alt >= 0.0 {
                        format!("Alt {alt:+.1}° {}", azimuth_to_cardinal(az))
                    } else {
                        format!("bajo horizonte ({alt:+.1}°)")
                    };
                    format!(" · {horizon}")
                } else {
                    String::new()
                };

                let title = format!(
                    "{sym} {phase_name} ({:.0}% · día {:.1}/29.5) · en {sign} {deg:.0}°{local_part} · {next_event}",
                    moon.illumination, moon.age_days
                );
                out.push(TickerItem {
                    title,
                    url: None,
                    source_name: badge,
                });
            }
            "estaciones" | "seasons" => {
                let badge = pick_badge(default_badge, "✦ Estación");
                let hem = location.map(|l| l.lat >= 0.0);
                let current_season = current_season_name(sun.lon, hem);
                let (next_name, next_jd) = next_cardinal_solar_event(jd, sun.lon, hem);
                let days_left = (next_jd - jd).max(0.0);
                let next_date_str = utc_from_jd(next_jd)
                    .with_timezone(&Local)
                    .format("%d/%m %H:%M")
                    .to_string();

                let countdown = if days_left < 1.0 {
                    let hrs = (days_left * 24.0).round() as i32;
                    format!("hoy (en ~{hrs} h, {next_date_str})")
                } else {
                    format!("en {:.1} d ({next_date_str})", days_left)
                };

                out.push(TickerItem {
                    title: format!("{current_season} · próximo {next_name} {countdown}"),
                    url: None,
                    source_name: badge,
                });
            }
            "planetas" | "planets" => {
                let badge = pick_badge(default_badge, "☿ Planetas");
                let planets = compute_classical_planets(jd, sun.lon);
                let joined = planets
                    .into_iter()
                    .map(|p| {
                        let (sign, deg) = ecliptic_sign(p.lon);
                        let vis = planet_visibility(p.elong);
                        format!("{} {} en {} {:.0}° ({})", p.symbol, p.name, sign, deg, vis)
                    })
                    .collect::<Vec<_>>()
                    .join("  ·  ");

                out.push(TickerItem {
                    title: joined,
                    url: None,
                    source_name: badge,
                });
            }
            "tiempo" | "dia_juliano" | "time" => {
                let badge = pick_badge(default_badge, "✦ Ciclo");
                let year_start = Utc
                    .with_ymd_and_hms(now_utc.year(), 1, 1, 0, 0, 0)
                    .single()
                    .unwrap_or(now_utc);
                let day_of_year =
                    (now_utc.signed_duration_since(year_start).num_seconds() as f64) / 86_400.0;
                let year_pct = (day_of_year / TROPICAL_YEAR * 100.0).clamp(0.0, 100.0);

                out.push(TickerItem {
                    title: format!(
                        "Día Juliano {:.2} · Año solar {:.1}% completado (día {}/{})",
                        jd,
                        year_pct,
                        now_local.ordinal(),
                        if is_leap_year(now_local.year()) { 366 } else { 365 }
                    ),
                    url: None,
                    source_name: badge,
                });
            }
            _ => {}
        }
    }

    out
}

fn pick_badge(custom: &str, default_label: &str) -> String {
    if custom.is_empty() || custom.eq_ignore_ascii_case("cosmos") {
        default_label.to_string()
    } else {
        custom.to_string()
    }
}

fn jd_from_utc(dt: chrono::DateTime<Utc>) -> f64 {
    (dt.timestamp_millis() as f64 / 86_400_000.0) + 2_440_587.5
}

fn utc_from_jd(jd: f64) -> chrono::DateTime<Utc> {
    let millis = ((jd - 2_440_587.5) * 86_400_000.0).round() as i64;
    Utc.timestamp_millis_opt(millis)
        .single()
        .unwrap_or_else(Utc::now)
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

#[inline]
fn norm360(deg: f64) -> f64 {
    let mut r = deg % 360.0;
    if r < 0.0 {
        r += 360.0;
    }
    r
}

#[inline]
fn signed_angle_diff(target: f64, current: f64) -> f64 {
    let mut d = norm360(target - current);
    if d > 180.0 {
        d -= 360.0;
    }
    d
}

fn ecliptic_sign(lon_deg: f64) -> (&'static str, f64) {
    let lon = norm360(lon_deg);
    let idx = ((lon / 30.0).floor() as usize).min(11);
    let deg_in_sign = lon - (idx as f64) * 30.0;
    (ZODIAC[idx], deg_in_sign)
}

struct SolarPos {
    lon: f64,
    ra: f64,
    dec: f64,
    eot_min: f64,
}

fn solar_position(jd: f64) -> SolarPos {
    let t = (jd - 2_451_545.0) / 36_525.0;
    let l0 = norm360(280.46646 + 36_000.76983 * t + 0.000_3032 * t * t);
    let m = norm360(357.52911 + 35_999.05029 * t - 0.000_1537 * t * t);
    let m_rad = m.to_radians();

    let c = (1.914602 - 0.004817 * t - 0.000014 * t * t) * m_rad.sin()
        + (0.019993 - 0.000101 * t) * (2.0 * m_rad).sin()
        + 0.000289 * (3.0 * m_rad).sin();

    let lon = norm360(l0 + c);
    let eps = (23.439291 - 0.0130042 * t).to_radians();
    let lon_rad = lon.to_radians();

    let ra = norm360((eps.cos() * lon_rad.sin()).atan2(lon_rad.cos()).to_degrees());
    let dec = (eps.sin() * lon_rad.sin()).asin().to_degrees();

    let y = (eps / 2.0).tan().powi(2);
    let e = 0.016_708_634 - 0.000_042_037 * t;
    let l0_rad = l0.to_radians();
    let eot_rad = y * (2.0 * l0_rad).sin()
        - 2.0 * e * m_rad.sin()
        + 4.0 * e * y * m_rad.sin() * (2.0 * l0_rad).cos()
        - 0.5 * y * y * (4.0 * l0_rad).sin()
        - 1.25 * e * e * (2.0 * m_rad).sin();
    let eot_min = eot_rad.to_degrees() * 4.0;

    SolarPos {
        lon,
        ra,
        dec,
        eot_min,
    }
}

fn compute_sunrise_sunset(jd: f64, lat_deg: f64, lon_deg: f64, offset_mins: f64) -> String {
    // Evaluamos el Sol al mediodía local aproximado del día actual
    let sun = solar_position(jd);
    let lat = lat_deg.to_radians();
    let dec = sun.dec.to_radians();
    let zenith = 90.833_f64.to_radians();

    let cos_ha = (zenith.cos() - lat.sin() * dec.sin()) / (lat.cos() * dec.cos());
    let noon_min = 720.0 - 4.0 * lon_deg - sun.eot_min + offset_mins;

    if cos_ha > 1.0 {
        return "Noche polar".to_string();
    }
    if cos_ha < -1.0 {
        return "Sol de medianoche".to_string();
    }

    let ha_deg = cos_ha.acos().to_degrees();
    let rise_min = noon_min - 4.0 * ha_deg;
    let set_min = noon_min + 4.0 * ha_deg;
    let day_mins = (8.0 * ha_deg).round() as i32;
    let day_h = day_mins / 60;
    let day_m = day_mins % 60;

    format!(
        "↑{} ↓{} ({}h {:02}m luz)",
        format_hhmm(rise_min),
        format_hhmm(set_min),
        day_h,
        day_m
    )
}

fn format_hhmm(minutes: f64) -> String {
    let mut m = minutes.round() as i32 % 1440;
    if m < 0 {
        m += 1440;
    }
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn solar_day_state(alt_deg: f64) -> &'static str {
    if alt_deg >= 0.0 {
        "día"
    } else if alt_deg >= -6.0 {
        "crepúsculo civil"
    } else if alt_deg >= -12.0 {
        "crepúsculo náutico"
    } else if alt_deg >= -18.0 {
        "crepúsculo astronómico"
    } else {
        "noche"
    }
}

fn equatorial_to_horizontal(
    jd: f64,
    ra_deg: f64,
    dec_deg: f64,
    lat_deg: f64,
    lon_deg: f64,
) -> (f64, f64) {
    let t = (jd - 2_451_545.0) / 36_525.0;
    let gmst = norm360(280.46061837 + 360.98564736629 * (jd - 2_451_545.0) + 0.000387933 * t * t);
    let lst = norm360(gmst + lon_deg);
    let ha = (lst - ra_deg).to_radians();
    let lat = lat_deg.to_radians();
    let dec = dec_deg.to_radians();

    let sin_alt = (lat.sin() * dec.sin() + lat.cos() * dec.cos() * ha.cos()).clamp(-1.0, 1.0);
    let alt = sin_alt.asin().to_degrees();

    let y = -ha.sin() * dec.cos();
    let x = dec.sin() * lat.cos() - dec.cos() * lat.sin() * ha.cos();
    let az = norm360(y.atan2(x).to_degrees());
    (alt, az)
}

fn azimuth_to_cardinal(az_deg: f64) -> &'static str {
    const DIRS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SO", "O", "NO"];
    let idx = (((norm360(az_deg) + 22.5) / 45.0).floor() as usize) % 8;
    DIRS[idx]
}

struct LunarPos {
    lon: f64,
    ra: f64,
    dec: f64,
    phase_angle: f64,
    illumination: f64,
    age_days: f64,
}

fn lunar_position(jd: f64, sun_lon: f64) -> LunarPos {
    let t = (jd - 2_451_545.0) / 36_525.0;
    let l_prime = norm360(218.3164477 + 481_267.88123421 * t);
    let d_elong = norm360(297.8501921 + 445_267.1114034 * t).to_radians();
    let m_sun = norm360(357.5291092 + 35_999.0502909 * t).to_radians();
    let m_moon = norm360(134.9633964 + 477_198.8675055 * t).to_radians();
    let f_arg = norm360(93.2720950 + 483_202.0175233 * t).to_radians();

    let dl = 6.288774 * m_moon.sin()
        + 1.274027 * (2.0 * d_elong - m_moon).sin()
        + 0.658314 * (2.0 * d_elong).sin()
        + 0.213618 * (2.0 * m_moon).sin()
        - 0.185116 * m_sun.sin()
        - 0.114332 * (2.0 * f_arg).sin();

    let lat_deg = 5.128122 * f_arg.sin()
        + 0.280602 * (m_moon + f_arg).sin()
        + 0.277693 * (m_moon - f_arg).sin()
        + 0.173237 * (2.0 * d_elong - f_arg).sin();

    let lon = norm360(l_prime + dl);
    let eps = (23.439291 - 0.0130042 * t).to_radians();
    let lon_r = lon.to_radians();
    let lat_r = lat_deg.to_radians();

    let sin_dec = (lat_r.sin() * eps.cos() + lat_r.cos() * eps.sin() * lon_r.sin()).clamp(-1.0, 1.0);
    let dec = sin_dec.asin().to_degrees();
    let ra = norm360(
        (lon_r.sin() * eps.cos() - lat_r.tan() * eps.sin())
            .atan2(lon_r.cos())
            .to_degrees(),
    );

    let phase_angle = norm360(lon - sun_lon);
    let illumination = 50.0 * (1.0 - phase_angle.to_radians().cos());
    let age_days = (phase_angle / 360.0) * SYNODIC_MONTH;

    LunarPos {
        lon,
        ra,
        dec,
        phase_angle,
        illumination,
        age_days,
    }
}

fn lunar_phase_info(phase_angle: f64) -> (&'static str, &'static str) {
    let p = norm360(phase_angle);
    if !(11.25..348.75).contains(&p) {
        ("●", "Luna nueva")
    } else if p < 78.75 {
        ("☽", "Luna creciente")
    } else if p < 101.25 {
        ("◐", "Cuarto creciente")
    } else if p < 168.75 {
        ("☽", "Gibosa creciente")
    } else if p < 191.25 {
        ("○", "Luna llena")
    } else if p < 258.75 {
        ("☾", "Gibosa menguante")
    } else if p < 281.25 {
        ("◑", "Cuarto menguante")
    } else {
        ("☾", "Luna menguante")
    }
}

fn current_season_name(sun_lon: f64, is_north: Option<bool>) -> &'static str {
    let q = ((norm360(sun_lon) / 90.0).floor() as usize).min(3);
    match is_north {
        Some(true) => match q {
            0 => "Primavera (Norte)",
            1 => "Verano (Norte)",
            2 => "Otoño (Norte)",
            _ => "Invierno (Norte)",
        },
        Some(false) => match q {
            0 => "Otoño (Sur)",
            1 => "Invierno (Sur)",
            2 => "Primavera (Sur)",
            _ => "Verano (Sur)",
        },
        None => match q {
            0 => "Cuadrante marzo–junio",
            1 => "Cuadrante junio–septiembre",
            2 => "Cuadrante septiembre–diciembre",
            _ => "Cuadrante diciembre–marzo",
        },
    }
}

fn next_cardinal_solar_event(jd: f64, sun_lon: f64, is_north: Option<bool>) -> (&'static str, f64) {
    let next_q = (((norm360(sun_lon) / 90.0).floor() as usize) + 1) % 4;
    let target_lon = (next_q as f64) * 90.0;

    let mut est_jd = jd + norm360(target_lon - sun_lon) / 0.985_647;
    for _ in 0..4 {
        let cur = solar_position(est_jd).lon;
        let diff = signed_angle_diff(target_lon, cur);
        est_jd += diff / 0.985_647;
    }

    let name = match (next_q, is_north) {
        (0, Some(true)) => "Equinoccio de primavera",
        (1, Some(true)) => "Solsticio de verano",
        (2, Some(true)) => "Equinoccio de otoño",
        (3, Some(true)) => "Solsticio de invierno",
        (0, Some(false)) => "Equinoccio de otoño",
        (1, Some(false)) => "Solsticio de invierno",
        (2, Some(false)) => "Equinoccio de primavera",
        (3, Some(false)) => "Solsticio de verano",
        (0, None) => "Equinoccio de marzo",
        (1, None) => "Solsticio de junio",
        (2, None) => "Equinoccio de septiembre",
        _ => "Solsticio de diciembre",
    };

    (name, est_jd)
}

struct PlanetElements {
    symbol: &'static str,
    name: &'static str,
    a: f64,
    e: f64,
    i_deg: f64,
    l0_deg: f64,
    l_rate: f64,
    varpi_deg: f64,
    omega_deg: f64,
}

struct PlanetPos {
    symbol: &'static str,
    name: &'static str,
    lon: f64,
    elong: f64,
}

/// Elementos keplerianos J2000 (Standish / JPL, siglo juliano desde J2000).
fn heliocentric_xyz(el: &PlanetElements, t: f64) -> (f64, f64, f64) {
    let l = norm360(el.l0_deg + el.l_rate * t);
    let m = norm360(l - el.varpi_deg).to_radians();
    let e = el.e;

    let mut ecc = m;
    for _ in 0..5 {
        ecc -= (ecc - e * ecc.sin() - m) / (1.0 - e * ecc.cos());
    }

    let x_orb = el.a * (ecc.cos() - e);
    let y_orb = el.a * (1.0 - e * e).sqrt() * ecc.sin();

    let omega = (el.varpi_deg - el.omega_deg).to_radians();
    let big_o = el.omega_deg.to_radians();
    let inc = el.i_deg.to_radians();

    let cos_w = omega.cos();
    let sin_w = omega.sin();
    let cos_o = big_o.cos();
    let sin_o = big_o.sin();
    let cos_i = inc.cos();
    let sin_i = inc.sin();

    let x = (cos_w * cos_o - sin_w * sin_o * cos_i) * x_orb
        + (-sin_w * cos_o - cos_w * sin_o * cos_i) * y_orb;
    let y = (cos_w * sin_o + sin_w * cos_o * cos_i) * x_orb
        + (-sin_w * sin_o + cos_w * cos_o * cos_i) * y_orb;
    let z = (sin_w * sin_i) * x_orb + (cos_w * sin_i) * y_orb;
    (x, y, z)
}

fn compute_classical_planets(jd: f64, sun_lon: f64) -> Vec<PlanetPos> {
    const EARTH: PlanetElements = PlanetElements {
        symbol: "⊕",
        name: "Tierra",
        a: 1.000_002_61,
        e: 0.016_711_23,
        i_deg: 0.0,
        l0_deg: 100.464_571_66,
        l_rate: 35_999.372_449_81,
        varpi_deg: 102.937_681_93,
        omega_deg: 0.0,
    };

    const PLANETS: [PlanetElements; 5] = [
        PlanetElements {
            symbol: "☿",
            name: "Mercurio",
            a: 0.387_099_27,
            e: 0.205_635_93,
            i_deg: 7.004_979_02,
            l0_deg: 252.250_323_50,
            l_rate: 149_472.674_111_75,
            varpi_deg: 77.457_796_28,
            omega_deg: 48.330_765_93,
        },
        PlanetElements {
            symbol: "♀",
            name: "Venus",
            a: 0.723_335_66,
            e: 0.006_776_72,
            i_deg: 3.394_676_05,
            l0_deg: 181.979_099_50,
            l_rate: 58_517.815_387_29,
            varpi_deg: 131.602_467_18,
            omega_deg: 76.679_842_55,
        },
        PlanetElements {
            symbol: "♂",
            name: "Marte",
            a: 1.523_710_34,
            e: 0.093_394_10,
            i_deg: 1.849_691_42,
            l0_deg: 355.453_32,
            l_rate: 19_140.302_684_99,
            varpi_deg: 336.056_37,
            omega_deg: 49.559_538_91,
        },
        PlanetElements {
            symbol: "♃",
            name: "Júpiter",
            a: 5.202_887_00,
            e: 0.048_386_24,
            i_deg: 1.304_396_95,
            l0_deg: 34.396_440_51,
            l_rate: 3_034.746_127_75,
            varpi_deg: 14.728_479_83,
            omega_deg: 100.473_909_09,
        },
        PlanetElements {
            symbol: "♄",
            name: "Saturno",
            a: 9.536_675_94,
            e: 0.053_861_79,
            i_deg: 2.485_991_87,
            l0_deg: 49.954_244_23,
            l_rate: 1_222.493_622_01,
            varpi_deg: 92.598_878_31,
            omega_deg: 113.662_424_48,
        },
    ];

    let t = (jd - 2_451_545.0) / 36_525.0;
    let (xe, ye, _ze) = heliocentric_xyz(&EARTH, t);

    PLANETS
        .iter()
        .map(|p| {
            let (xp, yp, _zp) = heliocentric_xyz(p, t);
            let lon = norm360((yp - ye).atan2(xp - xe).to_degrees());
            let elong = signed_angle_diff(lon, sun_lon);
            PlanetPos {
                symbol: p.symbol,
                name: p.name,
                lon,
                elong,
            }
        })
        .collect()
}

fn planet_visibility(elong: f64) -> String {
    let abs_e = elong.abs();
    if abs_e < 12.0 {
        "cerca del Sol".to_string()
    } else if abs_e > 155.0 {
        "en oposición".to_string()
    } else if elong > 0.0 {
        format!("vespertino {:.0}°", abs_e)
    } else {
        format!("matutino {:.0}°", abs_e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn astronomy_generates_valid_items() {
        let keys: Vec<String> = ["sol", "luna", "estaciones", "planetas", "tiempo"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let items = compute("Cosmos", &keys, None);
        assert_eq!(items.len(), 5);
        for item in &items {
            println!("[{}] {}", item.source_name, item.title);
            assert!(!item.title.is_empty());
        }
    }
}
