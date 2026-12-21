//! Bounded, locale-independent readers. Never include output in an error.
use underglow::meter::{FieldSample, Milli, UnavailableReason};

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(super) enum ReadError {
    #[error("command output exceeds the text limits")]
    Limit,
    #[error("unexpected command output")]
    Invalid,
}

use ReadError::{Invalid, Limit};

const MAX_BYTES: usize = 256 * 1024;
const MAX_LINES: usize = 4096;
const MAX_LINE: usize = 16 * 1024;

#[derive(Default)]
pub(super) struct TextLimits {
    bytes: usize,
    newlines: usize,
    width: usize,
}

impl TextLimits {
    pub fn accept(&mut self, chunk: &[u8]) -> Result<(), ReadError> {
        if chunk.len() > MAX_BYTES - self.bytes {
            return Err(Limit);
        }
        self.bytes += chunk.len();
        for &byte in chunk {
            if self.newlines >= MAX_LINES {
                return Err(Limit);
            }
            if byte == b'\n' {
                self.newlines += 1;
                self.width = 0;
            } else {
                self.width += 1;
                if self.width > MAX_LINE {
                    return Err(Limit);
                }
            }
        }
        Ok(())
    }
}

fn text(bytes: &[u8]) -> Result<&str, ReadError> {
    TextLimits::default().accept(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| Invalid)?;
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n'))
    {
        return Err(Invalid);
    }
    Ok(text)
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Disk {
    pub used_percent: FieldSample,
    pub available_gib: FieldSample,
}

const MISSING: FieldSample = FieldSample::Unavailable(UnavailableReason::MissingField);

fn integer(token: &str) -> Result<i64, ReadError> {
    token.parse().map_err(|_| Invalid)
}

fn available(token: &str) -> Result<FieldSample, ReadError> {
    if token == "-" {
        return Ok(MISSING);
    }
    let kib = i128::from(integer(token)?);
    let scaled = kib.signum() * ((kib.abs() * 1000 + (1 << 19)) >> 20);
    let value = Milli::new(scaled.try_into().map_err(|_| Invalid)?).map_err(|_| Invalid)?;
    Ok(FieldSample::Ready(value))
}

fn percent(token: &str) -> Result<FieldSample, ReadError> {
    if token == "-" {
        return Ok(MISSING);
    }
    let scaled = integer(token.strip_suffix('%').ok_or(Invalid)?)?
        .checked_mul(1000)
        .ok_or(Invalid)?;
    Ok(FieldSample::Ready(Milli::new(scaled).map_err(|_| Invalid)?))
}

/// Match the columns, not the device name. Mount names may contain spaces.
pub(super) fn disk(bytes: &[u8], expected_mount: &str) -> Result<Disk, ReadError> {
    let mut lines = text(bytes)?.lines().filter(|s| !s.trim_ascii().is_empty());
    let header = lines
        .next()
        .ok_or(Invalid)?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    if !matches!(
        header.as_slice(),
        [
            "Filesystem",
            "1024-blocks",
            "Used",
            "Available",
            "Capacity" | "Use%",
            "Mounted",
            "on"
        ]
    ) {
        return Err(Invalid);
    }
    let row = lines.next().ok_or(Invalid)?.trim_ascii_end();
    if lines.next().is_some() {
        return Err(Invalid);
    }
    // Check the exact suffix as well as its column. A bare "/" must never
    // match the last character of some other mount.
    let prefix = row.strip_suffix(expected_mount).ok_or(Invalid)?;
    let mount_column = prefix.split_ascii_whitespace().count();
    let words: Vec<_> = row.split_ascii_whitespace().collect();
    let mut found = None;
    for (index, columns) in words.windows(5).enumerate().skip(1) {
        let [total, used, free, pct, mount] = columns else {
            unreachable!()
        };
        if !mount.starts_with('/')
            || !(pct.ends_with('%') || *pct == "-")
            || integer(total).is_err()
            || integer(used).is_err()
        {
            continue;
        }
        if found.is_some() || index + 4 != mount_column {
            return Err(Invalid);
        }
        found = Some(Disk {
            used_percent: percent(pct)?,
            available_gib: available(free)?,
        });
    }
    found.ok_or(Invalid)
}

// Keep the second output shape fixture-only until custom sources are reviewed.
#[cfg(test)]
fn number(bytes: &[u8], suffix: &str) -> Result<Milli, ReadError> {
    let token = text(bytes)?
        .trim_ascii()
        .strip_suffix(suffix)
        .ok_or(Invalid)?;
    if token.contains(char::is_whitespace) {
        return Err(Invalid);
    }
    Milli::parse_json(token)
        .map(|n| n.value)
        .map_err(|_| Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "Filesystem 1024-blocks Used Available Capacity Mounted on\n";
    fn parse(row: &str) -> Result<Disk, ReadError> {
        disk(format!("{HEADER}{row}").as_bytes(), "/")
    }

    #[test]
    fn volume_names_are_opaque_and_mount_must_match() {
        let data = b"\nFilesystem 1024-blocks Used Available Use% Mounted on\nmy disk\t100 40 60 41%  /Volumes/My  Drive\n\n";
        let result = disk(data, "/Volumes/My  Drive").unwrap();
        assert_eq!(
            result.used_percent,
            FieldSample::Ready(Milli::new(41_000).unwrap())
        );
        assert_eq!(disk(data, "/Volumes/My Drive"), Err(Invalid));
        assert_eq!(disk(data, "/"), Err(Invalid));
        assert_eq!(parse("dev 1 2 3 4% /other/"), Err(Invalid));
        assert_eq!(
            disk(
                include_bytes!("../../tests/fixtures/commands/macos-root.txt"),
                "/System/Volumes/Data"
            ),
            Err(Invalid)
        );
    }

    #[test]
    fn exact_signed_rounding_and_independent_missing_fields() {
        for (kib, milli) in [
            (65536, 63),
            (-65536, -63),
            (-65535, -62),
            (524288, 500),
            (0, 0),
        ] {
            let d = parse(&format!("dev 1 0 {kib} - /")).unwrap();
            assert_eq!(d.used_percent, MISSING);
            assert_eq!(
                d.available_gib,
                FieldSample::Ready(Milli::new(milli).unwrap())
            );
        }
        let d = parse("dev 1 0 - -2% /").unwrap();
        assert_eq!(d.available_gib, MISSING);
        assert_eq!(
            d.used_percent,
            FieldSample::Ready(Milli::new(-2000).unwrap())
        );
    }

    #[test]
    fn reject_invalid_ambiguous_and_overflowing_records() {
        for row in [
            "",
            "dev\n1 2 3 4% /",
            "dev 1 2 3 4% /\ndev 1 2 3 4% /",
            "1 2 3 4% /",
            "dev 1 2 3 4% relative",
            "dev 1 2 3 4% /extra 1 2 3 4% /",
            "dev 1 2 3 4 /",
            "dev 1 2 3 4.0% /",
            "dev 1 2 3 -% /",
            "dev 1 2 NaN 0% /",
            "dev 1 2 3 1000000001% /",
            "dev 1 2 3 9223372036854775807% /",
            "dev 1 2 -9223372036854775808 1% /",
            "dev 1 2 18446744073709551616 0% /",
            "dev\x1b 1 2 3 4% /",
            "dev\0 1 2 3 4% /",
        ] {
            assert_eq!(parse(row), Err(Invalid), "{row:?}");
        }
        for header in ["512-blocks", "1K-blocks", ""] {
            let record = HEADER.replace("1024-blocks", header) + "dev 1 2 3 4% /";
            assert_eq!(disk(record.as_bytes(), "/"), Err(Invalid));
        }
        assert_eq!(disk(b"\xff", "/"), Err(Invalid));
    }

    #[test]
    fn bound_bytes_lines_and_width_including_chunk_boundaries() {
        let mut limits = TextLimits::default();
        let mut block = [b' '; MAX_LINE];
        block[MAX_LINE - 1] = b'\n';
        for _ in 0..MAX_BYTES / MAX_LINE {
            limits.accept(&block).unwrap();
        }
        assert_eq!(limits.accept(b" "), Err(Limit));
        assert_eq!(disk(&[b'\n'; MAX_LINES + 1], "/"), Err(Limit));
        assert_eq!(disk(&[b' '; MAX_LINE + 1], "/"), Err(Limit));
        let mut limits = TextLimits::default();
        limits.accept(&[b'\n'; MAX_LINES - 1]).unwrap();
        limits.accept(&[b'x'; MAX_LINE]).unwrap();
        assert_eq!(limits.accept(b"y"), Err(Limit));
        limits.accept(b"\n").unwrap();
        assert_eq!(limits.accept(b"y"), Err(Limit));
    }

    #[test]
    fn scalar_fixture_and_literal_suffix() {
        assert_eq!(
            number(
                include_bytes!("../../tests/fixtures/commands/cores.txt"),
                ""
            )
            .unwrap()
            .get(),
            12000
        );
        assert_eq!(number(b"  -1.2345 C\n", " C").unwrap().get(), -1235);
        for bad in ["1\n2", "1 warning", "1%", "NaN", "inf", "null", ""] {
            assert_eq!(number(bad.as_bytes(), ""), Err(Invalid));
        }
    }
}
