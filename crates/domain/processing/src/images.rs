//! A data, o local e a câmara de uma imagem, a partir dos campos do EXIF que o parser leu.
//!
//! Os nomes e os números são os da norma (CIPA DC-008). Uma câmara pode mentir, e o EXIF pode ter sido
//! alterado: isto é o que a imagem diz de si própria.

use crate::records::Value;

/// Um texto maior do que isto não é o nome de uma câmara.
const MAX_TEXT: usize = 200;

/// De que campo veio a data. As últimas só servem se faltarem as primeiras.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TakenKind {
    /// Quando se tirou a fotografia.
    Original,
    /// Quando ficou em digital: numa digitalização, não é o mesmo.
    Digitized,
    /// A última alteração, que pode ser a de um programa.
    Modified,
}

impl TakenKind {
    /// O texto da base.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Original => "ORIGINAL",
            Self::Digitized => "DIGITIZED",
            Self::Modified => "MODIFIED",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub kind: TakenKind,
    /// Como está na imagem: a hora do relógio da câmara.
    pub raw: String,
    /// `+02:00`, se a câmara o disse.
    pub offset: Option<String>,
    /// Em UTC, só se se sabe o fuso.
    pub time_ms: Option<i64>,
}

/// O que se percebeu de uma imagem. `None` é sempre «não o diz, ou não se percebe».
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Image {
    pub taken: Option<Taken>,
    /// A hora que os satélites deram, em UTC: a da última vez que o telefone soube onde estava.
    pub gps_time_ms: Option<i64>,
    /// Graus, com o sul e o oeste negativos.
    pub place: Option<(f64, f64)>,
    /// Metros.
    pub altitude: Option<f64>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub software: Option<String>,
}

/// Junta os campos de uma imagem, à medida que chegam. Se um vier duas vezes, conta o primeiro.
#[derive(Debug, Default)]
pub struct Fields {
    dates: [Option<String>; 3],
    offsets: [Option<String>; 3],
    make: Option<String>,
    model: Option<String>,
    software: Option<String>,
    references: [Option<String>; 2],
    angles: [Option<f64>; 2],
    below_sea: Option<i64>,
    altitude: Option<f64>,
    gps_day: Option<String>,
    gps_time: Option<f64>,
}

impl Fields {
    pub fn add(&mut self, group: &str, tag: i64, value: &Value<'_>) {
        let [original, digitized, modified] = &mut self.dates;
        let [original_offset, digitized_offset, modified_offset] = &mut self.offsets;
        let [north, east] = &mut self.references;
        let slot = match (group, tag) {
            ("image", 0x010f) => &mut self.make,
            ("image", 0x0110) => &mut self.model,
            ("image", 0x0131) => &mut self.software,
            ("image", 0x0132) => modified,
            ("exif", 0x9003) => original,
            ("exif", 0x9004) => digitized,
            ("exif", 0x9010) => modified_offset,
            ("exif", 0x9011) => original_offset,
            ("exif", 0x9012) => digitized_offset,
            ("gps", 1) => north,
            ("gps", 3) => east,
            ("gps", 0x1d) => &mut self.gps_day,
            ("gps", _) => return self.add_number(tag, value),
            _ => return,
        };
        if slot.is_none() {
            *slot = text(value);
        }
    }

    fn add_number(&mut self, tag: i64, value: &Value<'_>) {
        let [latitude, longitude] = &mut self.angles;
        let slot = match tag {
            2 => latitude,
            4 => longitude,
            6 => &mut self.altitude,
            7 => &mut self.gps_time,
            5 => {
                if let Value::Int(value) = value {
                    self.below_sea.get_or_insert(*value);
                }
                return;
            }
            _ => return,
        };
        if slot.is_none() {
            *slot = sixtieths(value);
        }
    }

    #[must_use]
    pub fn image(self) -> Image {
        let kinds = [
            TakenKind::Original,
            TakenKind::Digitized,
            TakenKind::Modified,
        ];
        let dates = self.dates.into_iter().zip(self.offsets).zip(kinds);
        let taken = dates.filter_map(|((raw, offset), kind)| {
            let raw = raw?;
            // Uma câmara sem relógio escreve zeros ou espaços.
            let local = local_ms(&raw)?;
            let minutes = offset.as_deref().and_then(offset_minutes);
            Some(Taken {
                kind,
                time_ms: minutes.map(|minutes| local - minutes * 60_000),
                offset: offset.filter(|_| minutes.is_some()),
                raw,
            })
        });
        let gps_day = self.gps_day.as_deref();
        let gps_time = self.gps_time.filter(|hours| (0.0..24.0).contains(hours));
        let gps_day = gps_day.and_then(|day| local_ms(&format!("{day} 00:00:00")));
        #[allow(clippy::cast_possible_truncation)]
        let gps_time_ms = gps_day
            .zip(gps_time)
            .map(|(day, hours)| day + (hours * 3_600_000.0).round() as i64);
        let [north, east] = self.references;
        let [latitude, longitude] = self.angles;
        let latitude = angle(latitude, north.as_deref(), ["N", "S"], 90.0);
        let longitude = angle(longitude, east.as_deref(), ["E", "W"], 180.0);
        Image {
            taken: taken.min_by_key(|taken| taken.kind),
            gps_time_ms,
            // Zero e zero é no meio do Atlântico: é o que se escreve sem saber onde se está.
            place: latitude.zip(longitude).filter(|place| *place != (0.0, 0.0)),
            altitude: self.altitude.map(|altitude| {
                // Desde 2023, também há 2 e 3: acima e abaixo do elipsoide.
                if matches!(self.below_sea, Some(1 | 3)) {
                    -altitude
                } else {
                    altitude
                }
            }),
            make: self.make,
            model: self.model,
            software: self.software,
        }
    }
}

fn text(value: &Value<'_>) -> Option<String> {
    let Value::Text(raw) = value else {
        return None;
    };
    let text = String::from_utf8_lossy(raw);
    let text = text.split('\0').next()?.trim();
    (!text.is_empty()).then(|| text.chars().take(MAX_TEXT).collect())
}

/// Até três frações, em que cada uma vale um sessenta avos da anterior: graus, minutos e segundos, ou
/// horas. Uma dividida por zero quer dizer que não se sabe.
fn sixtieths(value: &Value<'_>) -> Option<f64> {
    let Value::Text(raw) = value else {
        return None;
    };
    let mut total = 0.0;
    let mut worth = 1.0;
    let parts: Vec<_> = std::str::from_utf8(raw).ok()?.split(' ').collect();
    if parts.len() > 3 {
        return None;
    }
    for part in parts {
        let (above, below) = part.split_once('/')?;
        let (above, below): (f64, f64) = (above.parse().ok()?, below.parse().ok()?);
        // Há quem não ponha os segundos, e escreva 0/0.
        if below == 0.0 && (above != 0.0 || worth == 1.0) {
            return None;
        }
        total += if below == 0.0 { 0.0 } else { above / below } * worth;
        worth /= 60.0;
    }
    (total.is_finite() && total >= 0.0).then_some(total)
}

/// Sem se saber de que lado é, não é um sítio.
fn angle(value: Option<f64>, side: Option<&str>, sides: [&str; 2], most: f64) -> Option<f64> {
    let value = value.filter(|value| *value <= most)?;
    let [positive, negative] = sides;
    match side? {
        side if side == positive => Some(value),
        side if side == negative => Some(-value),
        _ => None,
    }
}

/// `+02:00` em minutos.
fn offset_minutes(offset: &str) -> Option<i64> {
    let (sign, rest) = match offset.split_at_checked(1)? {
        ("+", rest) => (1, rest),
        ("-", rest) => (-1, rest),
        ("Z", "") => return Some(0),
        _ => return None,
    };
    let (hours, minutes) = rest.split_once(':')?;
    let (hours, minutes) = (number(hours, 2, 0..=14)?, number(minutes, 2, 0..=59)?);
    Some(sign * (hours * 60 + minutes))
}

fn number(text: &str, digits: usize, range: std::ops::RangeInclusive<i64>) -> Option<i64> {
    let valid = text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit());
    let number = text.parse().ok().filter(|_| valid)?;
    range.contains(&number).then_some(number)
}

/// `2025:03:07 18:21:05` em milissegundos desde 1970, como se fosse UTC. Há programas que escrevem a data
/// com hífenes ou com um `T`.
fn local_ms(raw: &str) -> Option<i64> {
    let (day, time) = raw.split_once([' ', 'T'])?;
    let mut day = day.split([':', '-']);
    let year = number(day.next()?, 4, 1..=9999)?;
    let month = number(day.next()?, 2, 1..=12)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let date = number(day.next()?, 2, 1..=last)?;
    let mut time = time.split(':');
    let hours = number(time.next()?, 2, 0..=23)?;
    let minutes = number(time.next()?, 2, 0..=59)?;
    let seconds = number(time.next()?, 2, 0..=60)?;
    if day.next().is_some() || time.next().is_some() {
        return None;
    }
    // Dias desde 1970, com os anos a começar em março (Howard Hinnant).
    let year = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + date - 1;
    let days = 365 * year + year / 4 - year / 100 + year / 400 + of_year - 719_468;
    Some((((days * 24 + hours) * 60 + minutes) * 60 + seconds) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(fields: &[(&str, i64, Value<'_>)]) -> Image {
        let mut all = Fields::default();
        for (group, tag, value) in fields {
            all.add(group, *tag, value);
        }
        all.image()
    }

    const PLACE: [(&str, i64, Value<'_>); 4] = [
        ("gps", 1, Value::Text(b"S")),
        ("gps", 2, Value::Text(b"25/1 58/1 1234/100")),
        ("gps", 3, Value::Text(b"E")),
        ("gps", 4, Value::Text(b"32/1 34/1 5678/100")),
    ];

    #[test]
    fn a_photo_says_when_where_and_with_what() {
        let mut fields = PLACE.to_vec();
        fields.extend([
            ("image", 0x010f, Value::Text(b"samsung ")),
            ("image", 0x0110, Value::Text(b"SM-A155F")),
            // O da miniatura não conta.
            ("thumbnail", 0x0110, Value::Text(b"outra")),
            ("image", 0x0110, Value::Text(b"segunda")),
            ("image", 0x0132, Value::Text(b"2025:03:08 10:00:00")),
            ("exif", 0x9003, Value::Text(b"2025:03:07 18:21:05")),
            ("exif", 0x9011, Value::Text(b"+02:00")),
            ("gps", 5, Value::Int(1)),
            ("gps", 6, Value::Text(b"123/10")),
            ("gps", 7, Value::Text(b"16/1 21/1 4/1")),
            ("gps", 0x1d, Value::Text(b"2025:03:07")),
        ]);
        let found = image(&fields);
        let taken = found.taken.unwrap();
        assert_eq!(
            (&*taken.raw, taken.kind),
            ("2025:03:07 18:21:05", TakenKind::Original)
        );
        // 2025-03-07T16:21:05Z.
        assert_eq!(taken.time_ms, Some(1_741_364_465_000));
        assert_eq!(found.gps_time_ms, Some(1_741_364_464_000));
        let (latitude, longitude) = found.place.unwrap();
        assert!((latitude + 25.970_094).abs() < 1e-6 && (longitude - 32.582_439).abs() < 1e-6);
        assert_eq!(found.altitude, Some(-12.3));
        assert_eq!(found.make.as_deref(), Some("samsung"));
        assert_eq!(found.model.as_deref(), Some("SM-A155F"));
    }

    #[test]
    fn what_the_photo_does_not_say_stays_unknown() {
        // Sem fuso, a hora não se converte.
        let found = image(&[("image", 0x0132, Value::Text(b"2024:02:29 00:00:00\0"))]);
        let taken = found.taken.unwrap();
        assert_eq!(
            (taken.kind, taken.time_ms, taken.offset),
            (TakenKind::Modified, None, None)
        );
        for raw in [
            "",
            "0000:00:00 00:00:00",
            "    :  :     :  :  ",
            "2023:02:29 00:00:00",
            "2023:01:01 24:00:00",
            "2023:01:01",
            "+202:01:01 00:00:00",
            "2023:01:01 00:00:00:00",
        ] {
            let raw = Value::Text(raw.as_bytes());
            assert_eq!(image(&[("exif", 0x9003, raw)]).taken, None, "{raw:?}");
        }
        for offset in ["", "+2:00", "02:00", "+99:00", "+02:60", "ZZ", "+02:00:00"] {
            let raw = ("exif", 0x9003, Value::Text(b"2023:01:01 00:00:00"));
            let offset = ("exif", 0x9011, Value::Text(offset.as_bytes()));
            let taken = image(&[raw, offset]).taken.unwrap();
            assert_eq!((taken.time_ms, taken.offset), (None, None));
        }
        // Sem se saber o lado, ou com valores impossíveis, não é um sítio.
        for (index, value) in [
            (0, Value::Null),
            (0, Value::Text(b"X")),
            (1, Value::Text(b"0/0 0/0 0/0")),
            (1, Value::Text(b"91/1 0/1 0/1")),
            (1, Value::Text(b"-5/1 0/1 0/1")),
            (1, Value::Text(b"1/1 1/1 1/1 1/1")),
            (1, Value::Text(b"nada")),
            (3, Value::Int(3)),
        ] {
            let mut fields = PLACE;
            fields[index].2 = value;
            assert_eq!(image(&fields).place, None, "{value:?}");
        }
        let mut fields = PLACE;
        fields[1].2 = Value::Text(b"0/1 0/1 0/1");
        assert!(image(&fields).place.is_some());
        fields[3].2 = Value::Text(b"0/1 0/1 0/1");
        assert_eq!(image(&fields).place, None);
        // Só os segundos podem faltar.
        let mut fields = PLACE;
        fields[1].2 = Value::Text(b"25/1 30/1 0/0");
        assert_eq!(image(&fields).place.unwrap().0, -25.5);
    }

    #[test]
    fn dates_are_the_ones_of_the_calendar() {
        for (raw, seconds) in [
            ("1970:01:01 00:00:00", 0),
            ("2000:02:29 12:00:00", 951_825_600),
            ("1999-12-31T23:59:59", 946_684_799),
            ("2100:03:01 00:00:00", 4_107_542_400),
        ] {
            assert_eq!(local_ms(raw), Some(seconds * 1000), "{raw}");
        }
    }
}
