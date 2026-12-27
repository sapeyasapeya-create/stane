//! Source-side projection for a trusted operator. Only a predicate leaves this module.
//! Use an unbuffered reader. The caller controls the transport and the lifetime of
//! any copies it makes. Even the result can reveal sensitive information.

#![forbid(unsafe_code)]

use std::io::Read;

const INVALID: &str = "restricted reading unavailable or invalid";

#[derive(Default)]
struct Reading {
    byte: [u8; 1],
    value: i64,
    negative: bool,
}

impl Reading {
    fn advance(&mut self, reader: &mut impl Read) -> Result<bool, &'static str> {
        match reader.read(&mut self.byte) {
            Ok(0) => Ok(false),
            Ok(1) => Ok(true),
            _ => Err(INVALID),
        }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        // Best effort on normal returns, including errors. This cannot guarantee
        // erasure of registers, compiler temporaries, OS buffers or crash dumps.
        self.byte.fill(0);
        self.value = 0;
        self.negative = false;
        std::hint::black_box(self);
    }
}

/// Compare one canonical decimal i64 against an inclusive, trusted range.
/// Accept an optional LF or CRLF and require EOF. At most 23 one-byte reads
/// are attempted, including the EOF check. The source must close its stream.
/// Any read failure rejects the input without forwarding the underlying error.
pub fn classify(reader: impl Read, low: i64, high: i64) -> Result<bool, &'static str> {
    compare(reader, low, high, false)
}

/// A writer requires a line terminator as well as EOF. A producer killed
/// halfway through a number must not accidentally submit a shorter one.
pub fn classify_line(reader: impl Read, low: i64, high: i64) -> Result<bool, &'static str> {
    compare(reader, low, high, true)
}

fn compare(mut reader: impl Read, low: i64, high: i64, framed: bool) -> Result<bool, &'static str> {
    if low > high {
        return Err("invalid restricted range");
    }
    let mut reading = Reading::default();
    let mut present = reading.advance(&mut reader)?;
    if present && reading.byte[0] == b'-' {
        reading.negative = true;
        present = reading.advance(&mut reader)?;
    }

    let mut digits = 0;
    while present && reading.byte[0].is_ascii_digit() {
        if digits == 19 || (digits > 0 && reading.value == 0) {
            return Err(INVALID);
        }
        // Accumulate with the original sign so i64::MIN is representable.
        let digit = i64::from(reading.byte[0] - b'0');
        let signed = if reading.negative { -digit } else { digit };
        reading.value = reading
            .value
            .checked_mul(10)
            .and_then(|v| v.checked_add(signed))
            .ok_or(INVALID)?;
        digits += 1;
        present = reading.advance(&mut reader)?;
    }
    if (framed && !present) || digits == 0 || (reading.negative && reading.value == 0) {
        return Err(INVALID);
    }
    if present {
        if reading.byte[0] == b'\r' && !reading.advance(&mut reader)? {
            return Err(INVALID);
        }
        if reading.byte[0] != b'\n' || reading.advance(&mut reader)? {
            return Err(INVALID);
        }
    }
    Ok((low..=high).contains(&reading.value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn compares_inclusive_bounds_and_handles_all_line_endings() {
        assert_eq!(classify(&b"-4"[..], -4, 2), Ok(true));
        assert_eq!(classify(&b"2\n"[..], -4, 2), Ok(true));
        assert_eq!(classify(&b"0\r\n"[..], 0, 0), Ok(true));
        assert_eq!(classify(&b"-5"[..], -4, 2), Ok(false));
        assert_eq!(classify(&b"3"[..], -4, 2), Ok(false));
        let min = &b"-9223372036854775808\r\n"[..];
        let max = &b"9223372036854775807\n"[..];
        assert_eq!(classify(min, i64::MIN, i64::MIN), Ok(true));
        assert_eq!(classify(max, i64::MAX, i64::MAX), Ok(true));
    }

    #[test]
    fn rejects_noncanonical_input_overflow_and_trailing_data_uniformly() {
        let invalid: &[&[u8]] = &[
            b"",
            b"-",
            b"\n",
            b"+1",
            b"-0",
            b"-01",
            b"00",
            b"01",
            b" 4",
            b"4 ",
            b"2.1",
            b"7e2",
            b"\xff",
            b"1\0",
            b"9223372036854775808",
            b"-9223372036854775809",
            b"10000000000000000000",
            b"3\r",
            b"3\r0",
            b"3\n4",
            b"3\r\n4",
            b"3\n\n",
        ];
        for &input in invalid {
            assert_eq!(classify(input, i64::MIN, i64::MAX), Err(INVALID));
        }
    }

    #[test]
    fn invalid_bounds_leave_the_source_untouched() {
        let mut input = &b"2"[..];
        assert!(classify(&mut input, 2, 1).is_err());
        assert_eq!(input.len(), 1);
    }

    #[test]
    fn read_errors_even_after_a_valid_prefix_are_redacted() {
        struct Fault;
        impl Read for Fault {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("private source details"))
            }
        }
        let input = &b"-9223372036854775808\r\n"[..];
        for end in 0..=input.len() {
            let source = (&input[..end]).chain(Fault);
            assert_eq!(classify(source, -5, 5), Err(INVALID));
        }
    }

    #[test]
    fn bounds_reads_even_on_an_unterminated_stream() {
        let mut input = io::repeat(b'1').take(1000);
        assert_eq!(classify(&mut input, 0, 1), Err(INVALID));
        assert_eq!(input.limit(), 980);
    }
}
