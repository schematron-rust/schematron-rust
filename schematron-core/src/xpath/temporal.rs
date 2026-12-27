//! XML Schema date and time values.
//!
//! `xs:date`, `xs:dateTime` and `xs:time`, in the lexical forms XML Schema
//! defines, with the arithmetic needed to order them.
//!
//! Written rather than taken from a calendar crate because the requirement is
//! narrow — parse a lexical form, compare two values, read a component — and
//! a general date library would bring a great deal more than that. The
//! civil-date conversion below is the standard days-from-civil algorithm.
//!
//! A value with no timezone is treated as UTC. XPath 2.0 uses an implicit
//! timezone from the evaluation context; fixing it at UTC makes a validation
//! run reproducible on any machine, which this crate values more. See
//! `spec/xpath2/`.

use super::decimal;
use super::numeric;
use rust_decimal::Decimal;
use std::fmt;

/// Which of the two duration subtypes a [`Duration`] holds.
///
/// XPath 2.0 splits `xs:duration` in two because the general type is not
/// totally ordered: whether one month exceeds thirty days depends on the
/// month. Implementing the subtypes, and not the general type, means every
/// duration this crate produces can be compared with every other of its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DurationKind {
    /// `xs:yearMonthDuration`, counted in months.
    YearMonth,
    /// `xs:dayTimeDuration`, counted in seconds.
    DayTime,
}

impl DurationKind {
    /// The type name, as a schema author writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            DurationKind::YearMonth => "xs:yearMonthDuration",
            DurationKind::DayTime => "xs:dayTimeDuration",
        }
    }
}

/// A duration: a number of months, or a number of seconds.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::{Duration, DurationKind};
///
/// let ninety_days = Duration::parse("P90D", DurationKind::DayTime).unwrap();
/// assert_eq!(ninety_days.to_seconds(), 90.0 * 86_400.0);
///
/// let quarter = Duration::parse("P3M", DurationKind::YearMonth).unwrap();
/// assert_eq!(quarter.to_months(), 3);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Duration {
    kind: DurationKind,
    /// Months, for a yearMonthDuration.
    months: i64,
    /// Approximation for the public const accessor.
    seconds: f64,
    /// Parsed and calculated totals never round through the approximation.
    exact: Option<Decimal>,
}

impl Duration {
    /// The subtype this value has.
    #[must_use]
    pub const fn kind(&self) -> DurationKind {
        self.kind
    }

    /// The number of months, for a yearMonthDuration.
    #[must_use]
    pub const fn to_months(&self) -> i64 {
        self.months
    }

    /// The approximate number of seconds for a dayTimeDuration. Use
    /// [`Self::to_lexical`] to retain all stored decimal places.
    #[must_use]
    pub const fn to_seconds(&self) -> f64 {
        self.seconds
    }

    /// Builds a duration of a number of months.
    #[must_use]
    pub const fn from_months(months: i64) -> Self {
        Self {
            kind: DurationKind::YearMonth,
            months,
            seconds: 0.0,
            exact: Some(Decimal::ZERO),
        }
    }

    /// Builds a duration of a number of seconds.
    #[must_use]
    pub const fn from_seconds(seconds: f64) -> Self {
        Self {
            kind: DurationKind::DayTime,
            months: 0,
            seconds,
            exact: None,
        }
    }

    pub(super) fn from_decimal(seconds: Decimal) -> Self {
        Self {
            exact: Some(seconds),
            ..Self::from_seconds(decimal::to_f64(seconds))
        }
    }

    pub(super) fn decimal_seconds(self) -> Option<Decimal> {
        self.exact.or_else(|| {
            decimal::parse_lexical(&self.seconds.to_string())
                .filter(|value| !value.is_zero() || self.seconds == 0.0)
        })
    }

    fn compare_seconds(self, other: Self) -> Option<std::cmp::Ordering> {
        match (self.decimal_seconds(), other.decimal_seconds()) {
            (Some(a), Some(b)) => Some(a.cmp(&b)),
            _ => self.seconds.partial_cmp(&other.seconds),
        }
    }

    /// Absolute days, hours, minutes and decimal seconds. Divide only whole
    /// seconds so a fraction just below a minute cannot round up.
    pub(super) fn components(self) -> Option<[Decimal; 4]> {
        let total = self.decimal_seconds()?.abs();
        let whole = total.trunc().mantissa();
        Some([
            Decimal::from(whole / 86_400),
            Decimal::from(whole / 3600 % 24),
            Decimal::from(whole / 60 % 60),
            total % Decimal::from(60),
        ])
    }

    /// Whether the duration runs backwards.
    #[must_use]
    pub fn is_negative(&self) -> bool {
        match self.kind {
            DurationKind::YearMonth => self.months < 0,
            DurationKind::DayTime => self.seconds < 0.0,
        }
    }

    /// Parses a lexical form, `PnYnM` or `PnDTnHnMnS`, with an optional
    /// leading `-`.
    ///
    /// # Errors
    ///
    /// Returns a message naming the value and the type it failed to parse as.
    pub fn parse(text: &str, kind: DurationKind) -> Result<Duration, String> {
        let trimmed = text.trim_matches(crate::xml::is_xml_space);
        let reject = || format!("{trimmed:?} is not a valid {} value", kind.as_str());

        let (negative, rest) = match trimmed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, trimmed),
        };
        let rest = rest.strip_prefix('P').ok_or_else(reject)?;
        if rest.is_empty() {
            return Err(reject());
        }

        let (date_part, time_part) = match rest.split_once('T') {
            Some((date, time)) => {
                // A `T` must be followed by at least one component.
                if time.is_empty() {
                    return Err(reject());
                }
                (date, Some(time))
            }
            None => (rest, None),
        };

        let date_fields = parse_duration_fields(date_part, "YMD").ok_or_else(reject)?;
        let time_fields = match time_part {
            Some(time) => parse_duration_fields(time, "HMS").ok_or_else(reject)?,
            None => Vec::new(),
        };
        // Each subtype accepts only its own designators, even when their value is zero.
        match kind {
            DurationKind::YearMonth
                if date_fields.iter().any(|&(_, u)| u == 'D') || !time_fields.is_empty() =>
            {
                return Err(reject());
            }
            DurationKind::DayTime if date_fields.iter().any(|&(_, u)| matches!(u, 'Y' | 'M')) => {
                return Err(reject());
            }
            _ => {}
        }

        // Out-of-range field values are invalid data (RCA-DECL-5): rejected, not clamped.
        let (months, seconds) =
            duration_totals(&date_fields, &time_fields, negative).ok_or_else(reject)?;

        Ok(match kind {
            DurationKind::YearMonth => Duration::from_months(months),
            DurationKind::DayTime => {
                Duration::from_decimal(if negative { -seconds } else { seconds })
            }
        })
    }

    /// This value cast to another subtype, which keeps nothing: a number of
    /// months has no seconds, and the reverse. XPath 2.0 F&O §17.1.4.
    pub(crate) const fn cast(self, kind: DurationKind) -> Duration {
        match (self.kind, kind) {
            (DurationKind::YearMonth, DurationKind::DayTime) => Duration::from_seconds(0.0),
            (DurationKind::DayTime, DurationKind::YearMonth) => Duration::from_months(0),
            _ => self,
        }
    }

    /// The lexical form, as XPath's `string()` would render it.
    #[must_use]
    pub fn to_lexical(&self) -> String {
        let mut out = String::new();
        if self.is_negative() {
            out.push('-');
        }
        out.push('P');

        match self.kind {
            DurationKind::YearMonth => {
                // `unsigned_abs` cannot overflow at `i64::MIN`, unlike `abs`.
                let months = self.months.unsigned_abs();
                let (years, months) = (months / 12, months % 12);
                if years != 0 {
                    out.push_str(&format!("{years}Y"));
                }
                if months != 0 || years == 0 {
                    out.push_str(&format!("{months}M"));
                }
            }
            DurationKind::DayTime => {
                let Some([days, hours, minutes, seconds]) = self.components() else {
                    // Only possible via the public floating-point constructor.
                    return format!("{out}T{}S", self.seconds.abs());
                };
                if !days.is_zero() {
                    out.push_str(&format!("{days}D"));
                }
                if !hours.is_zero() || !minutes.is_zero() || !seconds.is_zero() {
                    out.push('T');
                    if !hours.is_zero() {
                        out.push_str(&format!("{hours}H"));
                    }
                    if !minutes.is_zero() {
                        out.push_str(&format!("{minutes}M"));
                    }
                    if !seconds.is_zero() {
                        out.push_str(&decimal::format(seconds));
                        out.push('S');
                    }
                } else if days.is_zero() {
                    out.push_str("T0S");
                }
            }
        }
        out
    }
}

impl fmt::Display for Duration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_lexical())
    }
}

impl PartialEq for Duration {
    /// XPath 2.0 F&O §10.4.5 (`op:duration-equal`): two durations are equal
    /// when both their month and second totals match, so `P0M` equals `PT0S`.
    fn eq(&self, other: &Self) -> bool {
        self.months == other.months
            && self.compare_seconds(*other) == Some(std::cmp::Ordering::Equal)
    }
}

impl PartialOrd for Duration {
    /// Orders two durations of the same subtype.
    ///
    /// `None` for two of different subtypes: whether a month exceeds thirty
    /// days has no answer, which is why the subtypes are separate.
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        if self.kind != other.kind {
            return None;
        }
        match self.kind {
            DurationKind::YearMonth => Some(self.months.cmp(&other.months)),
            DurationKind::DayTime => self.compare_seconds(*other),
        }
    }
}

/// Splits `1Y2M3D` into its `(value, unit)` fields, checking the unit order.
///
/// `units` gives the permitted letters in the order they must appear, which
/// is what rejects `P1M1Y`.
fn parse_duration_fields<'a>(text: &'a str, units: &str) -> Option<Vec<(&'a str, char)>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    let mut fields = Vec::new();
    let mut start = 0;
    let mut previous_unit: Option<usize> = None;

    for (index, c) in text.char_indices() {
        if c.is_ascii_digit() || c == '.' {
            continue;
        }
        let digits = &text[start..index];
        let position = units.find(c)?;
        if previous_unit.is_some_and(|previous| position <= previous) || digits.is_empty() {
            return None;
        }
        // Only seconds may carry a fractional part, with digits on both sides of `.`.
        if let Some((int_part, frac_part)) = digits.split_once('.') {
            if c != 'S' || int_part.is_empty() || frac_part.is_empty() || frac_part.contains('.') {
                return None;
            }
        }
        previous_unit = Some(position);
        fields.push((digits, c));
        start = index + 1;
    }
    // Trailing digits with no unit.
    (start == text.len()).then_some(fields)
}

/// Converts the already ordered lexical fields into the two stored totals.
///
/// The months are signed by `negative`; the seconds are not, because the
/// caller scales them by the sign.
///
/// `None` for an unknown unit, and for a year or month count that is not a whole
/// number or whose total does not fit an `i64`: no fallback is declared for
/// invalid data (RCA-DECL-5).
fn duration_totals(
    date_fields: &[(&str, char)],
    time_fields: &[(&str, char)],
    negative: bool,
) -> Option<(i64, Decimal)> {
    let mut year_months = 0_i64;
    let mut month_part = 0_i64;
    let mut seconds = Decimal::ZERO;
    for (value, unit) in date_fields {
        match unit {
            'Y' => year_months = value.parse::<i64>().ok()?.checked_mul(12)?,
            'M' => month_part = value.parse().ok()?,
            'D' => seconds = decimal::parse_lexical(value)?.checked_mul(Decimal::from(86_400))?,
            _ => return None,
        }
    }
    for (value, unit) in time_fields {
        let scale = match unit {
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        let part = decimal::parse_lexical(value)?.checked_mul(Decimal::from(scale))?;
        seconds = seconds.checked_add(part)?;
    }
    year_months
        .checked_add(month_part)
        .and_then(|months| {
            if negative {
                months.checked_neg()
            } else {
                Some(months)
            }
        })
        .map(|months| (months, seconds))
}

/// Adds a number of months to a date, clamping the day.
///
/// XML Schema requires the clamp: 31 January plus one month is 28 February,
/// or 29 February in a leap year, rather than overflowing into March.
///
/// `None` when the month count does not fit an `i64`; no fallback is declared
/// for it (RCA-DECL-5).
#[must_use]
pub fn add_months(temporal: &Temporal, months: i64) -> Option<Temporal> {
    let (year, month) = split_month_index(temporal.year(), temporal.month(), months);
    let (year, month) = i64::try_from(year).ok().zip(u32::try_from(month).ok())?;
    // XML Schema Part 2, E.1.2 declares the bound: the day is clamped to the
    // length of the resulting month.
    let day = temporal.day().min(days_in_month(year, month));

    Some(Temporal {
        year,
        month,
        day,
        ..*temporal
    })
}

/// The year and month that lie `months` after `year`-`month`, computed in `i128`.
///
/// The result is not narrowed here, because the caller owns the refusal for a
/// year that does not fit an `i64`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "RCA-EXC-2: |year| and |months| are at most 2^63 and month is below 2^32, so the \
              total is below 2^68 in magnitude and cannot overflow an i128; the divisor is 12"
)]
fn split_month_index(year: i64, month: u32, months: i64) -> (i128, i128) {
    let total = i128::from(year) * 12 + i128::from(month) - 1 + i128::from(months);
    (total.div_euclid(12), total.rem_euclid(12) + 1)
}

/// Adds a number of seconds to a date or time.
///
/// `None` when the instant, or the result, cannot be represented exactly.
#[must_use]
pub fn add_seconds(temporal: &Temporal, seconds: f64) -> Option<Temporal> {
    add_decimal_seconds(temporal, Duration::from_seconds(seconds).decimal_seconds()?)
}

/// Keep the carry separate from the fractional part. Even a decimal sum
/// can round up to 60 if its integer digits leave too few fractional places.
pub(super) fn add_decimal_seconds(temporal: &Temporal, seconds: Decimal) -> Option<Temporal> {
    let (utc_minutes, sec) = temporal.normalized_instant_in(UTC_OFFSET_MINUTES)?;
    let offset = temporal.offset_minutes().unwrap_or(UTC_OFFSET_MINUTES);
    let whole_minutes = i64::try_from(seconds.trunc().mantissa() / 60).ok()?;
    let fractions = sec.fract() + seconds.fract();
    let fraction = fractions - fractions.floor();
    let whole =
        sec.trunc().mantissa() + seconds.trunc().mantissa() % 60 + fractions.floor().mantissa();
    let carry_minutes = whole.div_euclid(60);
    let second = Decimal::from(whole.rem_euclid(60)) + fraction;
    // Dates discard the time after the carry. A time must retain all digits.
    if temporal.kind() != TemporalKind::Date && second.fract() != fraction {
        return None;
    }
    let local_minutes =
        utc_minutes + i128::from(offset) + i128::from(whole_minutes) + carry_minutes;
    from_local_minutes_and_seconds(
        temporal.kind(),
        local_minutes,
        second,
        temporal.offset_minutes(),
    )
}

/// The offset of UTC, in minutes: how a value with no timezone is read.
const UTC_OFFSET_MINUTES: i32 = 0;

/// Adjusts a temporal value to a new timezone, per XPath 2.0's
/// `adjust-date-to-timezone()`, `adjust-dateTime-to-timezone()`, and
/// `adjust-time-to-timezone()`.
///
/// One function serves all three because this crate's representation
/// already puts every kind in the shape the spec's own algorithm needs: a
/// `Date`'s hour/minute/second are already fixed at midnight, and a
/// `Time`'s year/month/day are already fixed at [`TIME_REFERENCE`] — the
/// exact "combine with 00:00:00" and "combine with 1972-12-31" recipes F&O
/// describes for those two forms, applied once here instead of three times.
///
/// `new_offset`: `None` removes the timezone. `Some(minutes)` sets it —
/// converting the instant `temporal` denotes, when it already had a
/// timezone (the local fields shift so the same instant is now expressed
/// at the new offset, which is how a date can roll to an adjacent day);
/// simply attaching the new offset with no conversion, when it had none,
/// since there is no instant yet to preserve.
///
/// `None` when the instant cannot be represented exactly.
#[must_use]
pub fn adjust_to_timezone(temporal: &Temporal, new_offset: Option<i32>) -> Option<Temporal> {
    match (temporal.offset_minutes, new_offset) {
        (None, target) => Some(Temporal {
            offset_minutes: target,
            ..*temporal
        }),
        (Some(_), None) => Some(Temporal {
            offset_minutes: None,
            ..*temporal
        }),
        (Some(_), Some(new)) => {
            let (utc_minutes, second) = temporal.normalized_instant_in(UTC_OFFSET_MINUTES)?;
            from_local_minutes_and_seconds(
                temporal.kind,
                utc_minutes + i128::from(new),
                second,
                Some(new),
            )
        }
    }
}

/// The date an `xs:time` is placed on, so that two times compare by their
/// time of day alone.
///
/// XML Schema uses 1972-12-31 for this, being a date that precedes a leap
/// second, so the choice is the standard's rather than arbitrary.
const TIME_REFERENCE: (i64, u32, u32) = (1972, 12, 31);

/// Which of the three types a [`Temporal`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TemporalKind {
    /// `xs:date`
    Date,
    /// `xs:dateTime`
    DateTime,
    /// `xs:time`
    Time,
}

impl TemporalKind {
    /// The type name, as a schema author writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TemporalKind::Date => "xs:date",
            TemporalKind::DateTime => "xs:dateTime",
            TemporalKind::Time => "xs:time",
        }
    }
}

/// A date, dateTime, or time.
///
/// Stored as its calendar components plus an optional timezone offset in
/// minutes, so that a component can be read back without recomputing it, and
/// separately as an instant for ordering.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::{Temporal, TemporalKind};
///
/// let date = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
/// assert_eq!(date.year(), 2026);
/// assert_eq!(date.month(), 8);
/// assert_eq!(date.day(), 21);
///
/// let earlier = Temporal::parse("2020-01-01", TemporalKind::Date).unwrap();
/// assert!(earlier < date);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Temporal {
    kind: TemporalKind,
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    /// Keep the public const accessor alongside the decimal used by XPath.
    second: f64,
    exact_second: Option<Decimal>,
    /// Offset from UTC in minutes; `None` means none was written.
    offset_minutes: Option<i32>,
}

impl Temporal {
    /// The type this value has.
    #[must_use]
    pub const fn kind(&self) -> TemporalKind {
        self.kind
    }

    /// The year. Negative for years before the common era.
    #[must_use]
    pub const fn year(&self) -> i64 {
        self.year
    }

    /// The month, 1 to 12.
    #[must_use]
    pub const fn month(&self) -> u32 {
        self.month
    }

    /// The day of the month, 1 to 31.
    #[must_use]
    pub const fn day(&self) -> u32 {
        self.day
    }

    /// The hour, 0 to 23.
    #[must_use]
    pub const fn hour(&self) -> u32 {
        self.hour
    }

    /// The minute, 0 to 59.
    #[must_use]
    pub const fn minute(&self) -> u32 {
        self.minute
    }

    /// The seconds, including any fractional part, rounded to a double.
    #[must_use]
    pub const fn second(&self) -> f64 {
        self.second
    }

    pub(super) const fn decimal_second(self) -> Option<Decimal> {
        self.exact_second
    }

    /// The timezone offset in minutes, if the value carried one.
    #[must_use]
    pub const fn offset_minutes(&self) -> Option<i32> {
        self.offset_minutes
    }

    /// Builds a value from UTC components.
    #[must_use]
    pub fn from_utc(
        kind: TemporalKind,
        year: i64,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: f64,
    ) -> Self {
        Self {
            kind,
            year,
            month,
            day,
            hour,
            minute,
            second,
            exact_second: Duration::from_seconds(second).decimal_seconds(),
            offset_minutes: Some(0),
        }
    }

    /// Parses a lexical form.
    ///
    /// # Errors
    ///
    /// Returns a message naming the value and the type it failed to parse as.
    /// A date typo must fail loudly; a silently false test would defeat the
    /// point of checking it.
    pub fn parse(text: &str, kind: TemporalKind) -> Result<Temporal, String> {
        let trimmed = text.trim_matches(crate::xml::is_xml_space);
        let reject = || format!("{trimmed:?} is not a valid {} value", kind.as_str());

        let (body, offset) = split_timezone(trimmed).ok_or_else(reject)?;

        let parsed = match kind {
            TemporalKind::Date => parse_date(body).map(|(y, m, d)| (y, m, d, 0, 0, Decimal::ZERO)),
            TemporalKind::Time => parse_time(body).map(|(h, mi, s)| {
                (
                    TIME_REFERENCE.0,
                    TIME_REFERENCE.1,
                    TIME_REFERENCE.2,
                    h,
                    mi,
                    s,
                )
            }),
            TemporalKind::DateTime => {
                let (date, time) = body.split_once('T').ok_or_else(reject)?;
                let (year, month, day) = parse_date(date).ok_or_else(reject)?;
                let (hour, minute, second) = parse_time(time).ok_or_else(reject)?;
                Some((year, month, day, hour, minute, second))
            }
        };

        let (year, month, day, hour, minute, second) = parsed.ok_or_else(reject)?;
        if !is_valid_civil(year, month, day) {
            return Err(reject());
        }
        // A time keeps its reference date. Only a dateTime carries the
        // end-of-day spelling into the following local calendar date.
        let (year, month, day) = if hour == 24 && kind == TemporalKind::DateTime {
            next_day(year, month, day).ok_or_else(reject)?
        } else {
            (year, month, day)
        };

        Ok(Temporal {
            kind,
            year,
            month,
            day,
            hour: hour % 24,
            minute,
            second: decimal::to_f64(second),
            exact_second: Some(second),
            offset_minutes: offset,
        })
    }

    /// This value cast to another type, as XPath 2.0 F&O §17.1.5 defines: a
    /// dateTime gives up its time or its date, and a date starts at midnight.
    /// The timezone stays. `None` between a date and a time, which share nothing.
    pub(crate) fn cast(self, kind: TemporalKind) -> Option<Temporal> {
        let (year, month, day) = TIME_REFERENCE;
        match (self.kind, kind) {
            (TemporalKind::DateTime, TemporalKind::Date) => Some(Temporal {
                kind,
                hour: 0,
                minute: 0,
                second: 0.0,
                exact_second: Some(Decimal::ZERO),
                ..self
            }),
            (TemporalKind::DateTime, TemporalKind::Time) => Some(Temporal {
                kind,
                year,
                month,
                day,
                ..self
            }),
            (TemporalKind::Date, TemporalKind::DateTime) => Some(Temporal { kind, ..self }),
            _ => (self.kind == kind).then_some(self),
        }
    }

    /// Parses a lexical form without being told which type it is.
    ///
    /// Used when casting an untyped value to match the other operand of a
    /// comparison, where the target type is known — and when a schema writes
    /// a bare literal, where it is not.
    #[must_use]
    pub fn parse_any(text: &str) -> Option<Temporal> {
        for kind in [
            TemporalKind::DateTime,
            TemporalKind::Date,
            TemporalKind::Time,
        ] {
            if let Ok(value) = Temporal::parse(text, kind) {
                return Some(value);
            }
        }
        None
    }

    /// The instant this value denotes, in seconds from 1970-01-01T00:00:00Z,
    /// reading a value with no timezone as UTC.
    ///
    /// Use [`Temporal::to_seconds_in`] where the implicit timezone matters.
    ///
    /// `None` when the instant is too far from the epoch to be an exact `f64`.
    #[must_use]
    pub fn to_seconds(&self) -> Option<f64> {
        self.to_seconds_in(UTC_OFFSET_MINUTES)
    }

    /// The instant this value denotes, reading a value with no timezone as
    /// being in `implicit_minutes`.
    ///
    /// XPath 2.0 takes the implicit timezone from the evaluation context. See
    /// `spec/xpath2/` for why this crate defaults it to UTC.
    ///
    /// `None` when the date is too far from the epoch for its day count to be an
    /// exact `f64`: an instant that cannot be ordered is unknown, not zero.
    #[must_use]
    pub fn to_seconds_in(&self, implicit_minutes: i32) -> Option<f64> {
        let days = numeric::i64_to_f64(days_from_civil(self.year, self.month, self.day)?)?;
        let offset = f64::from(self.offset_minutes.unwrap_or(implicit_minutes)) * 60.0;
        Some(
            days * 86_400.0
                + f64::from(self.hour) * 3_600.0
                + f64::from(self.minute) * 60.0
                + self.second
                - offset,
        )
    }

    /// Normalizes the instant to exact UTC minutes plus residual seconds in
    /// `[0, 60)`, keeping sub-microsecond precision intact on modern dates.
    pub(crate) fn normalized_instant_in(&self, implicit_minutes: i32) -> Option<(i128, Decimal)> {
        let days = days_from_civil(self.year, self.month, self.day)?;
        let _ = numeric::i64_to_f64(days)?;
        let offset = i128::from(self.offset_minutes.unwrap_or(implicit_minutes));
        let utc_minutes =
            i128::from(days) * 1_440 + i128::from(self.hour) * 60 + i128::from(self.minute)
                - offset;
        Some((utc_minutes, self.decimal_second()?))
    }

    /// Orders two values, reading a value with no timezone as being in
    /// `implicit_minutes`.
    #[must_use]
    pub fn compare_in(
        &self,
        other: &Temporal,
        implicit_minutes: i32,
    ) -> Option<std::cmp::Ordering> {
        let left = self.normalized_instant_in(implicit_minutes)?;
        let right = other.normalized_instant_in(implicit_minutes)?;
        Some(left.cmp(&right))
    }

    /// The lexical form, as XPath's `string()` would render it.
    #[must_use]
    pub fn to_lexical(&self) -> String {
        let mut out = String::new();
        if matches!(self.kind, TemporalKind::Date | TemporalKind::DateTime) {
            if self.year < 0 {
                out.push('-');
            }
            out.push_str(&format!(
                "{:04}-{:02}-{:02}",
                self.year.unsigned_abs(),
                self.month,
                self.day
            ));
        }
        if self.kind == TemporalKind::DateTime {
            out.push('T');
        }
        if matches!(self.kind, TemporalKind::Time | TemporalKind::DateTime) {
            out.push_str(&format!("{:02}:{:02}:", self.hour, self.minute));
            let formatted = self
                .decimal_second()
                .map_or_else(|| super::value::format_number(self.second), decimal::format);
            if formatted.find('.').unwrap_or(formatted.len()) == 1 {
                out.push('0');
            }
            out.push_str(&formatted);
        }
        match self.offset_minutes {
            None => {}
            Some(0) => out.push('Z'),
            Some(minutes) => {
                let sign = if minutes < 0 { '-' } else { '+' };
                let minutes = minutes.unsigned_abs();
                out.push_str(&format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60));
            }
        }
        out
    }
}

impl fmt::Display for Temporal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_lexical())
    }
}

impl PartialEq for Temporal {
    fn eq(&self, other: &Self) -> bool {
        self.compare_in(other, UTC_OFFSET_MINUTES) == Some(std::cmp::Ordering::Equal)
    }
}

impl PartialOrd for Temporal {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.compare_in(other, UTC_OFFSET_MINUTES)
    }
}

/// The length of a `+hh:mm` or `-hh:mm` designator.
const TIMEZONE_TAIL_LEN: usize = 6;

/// Splits a trailing timezone designator from a lexical form.
///
/// Returns the body and the offset in minutes, or `None` if the designator is
/// malformed.
fn split_timezone(text: &str) -> Option<(&str, Option<i32>)> {
    if let Some(body) = text.strip_suffix('Z') {
        return Some((body, Some(0)));
    }
    // An offset is the last `+hh:mm` or `-hh:mm`. A leading `-` on a negative
    // year is not one, so only look at the tail.
    if let Some((body, tail)) = text
        .len()
        .checked_sub(TIMEZONE_TAIL_LEN)
        .and_then(|split| text.split_at_checked(split))
    {
        let (sign, rest) = match (tail.strip_prefix('+'), tail.strip_prefix('-')) {
            (Some(rest), _) => (1, rest),
            (None, Some(rest)) => (-1, rest),
            (None, None) => return Some((text, None)),
        };
        if !body.is_empty() {
            let (hours_text, after_hours) = rest.split_at_checked(2)?;
            let Some(minutes_text) = after_hours.strip_prefix(':') else {
                return Some((text, None));
            };
            let hours = two_digits(hours_text)?;
            let minutes = two_digits(minutes_text)?;
            if hours > 14 || minutes > 59 || (hours == 14 && minutes != 0) {
                return None;
            }
            return Some((body, Some(offset_minutes(hours, minutes, sign))));
        }
    }
    Some((text, None))
}

fn two_digits(text: &str) -> Option<i32> {
    let &[tens @ b'0'..=b'9', units @ b'0'..=b'9'] = text.as_bytes() else {
        return None;
    };
    Some(i32::from(tens - b'0') * 10 + i32::from(units - b'0'))
}

/// The signed offset in minutes of `hours:minutes` once their ranges are checked.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "RCA-EXC-2: hours is a two-character number, so at most 99 in magnitude, and \
              minutes is at most 59, so the total is below 6,100 in magnitude"
)]
fn offset_minutes(hours: i32, minutes: i32, sign: i32) -> i32 {
    (hours * 60 + minutes) * sign
}

/// Parses a strict two-digit ASCII decimal field (`00`..=`99`).
fn parse_two_digits(text: &str) -> Option<u32> {
    let [high, low] = text.as_bytes() else {
        return None;
    };
    if !high.is_ascii_digit() || !low.is_ascii_digit() {
        return None;
    }
    Some(u32::from(high - b'0') * 10 + u32::from(low - b'0'))
}

/// Parses `YYYY-MM-DD`, allowing a negative year and more than four digits.
fn parse_date(text: &str) -> Option<(i64, u32, u32)> {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let parts: Vec<&str> = rest.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    if parts[0].len() < 4
        || (parts[0].len() > 4 && parts[0].starts_with('0'))
        || !parts[0].bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year: i64 = parts[0].parse().ok()?;
    let month = parse_two_digits(parts[1])?;
    let day = parse_two_digits(parts[2])?;
    Some((if negative { -year } else { year }, month, day))
}

/// Parses `hh:mm:ss` with optional fractional seconds.
fn parse_time(text: &str) -> Option<(u32, u32, Decimal)> {
    if let Some(suffix) = text.strip_prefix("24:00:00") {
        // Test the digits directly so a tiny nonzero fraction cannot
        // underflow to zero and pass as midnight.
        let midnight = suffix.is_empty()
            || suffix.strip_prefix('.').is_some_and(|fraction| {
                !fraction.is_empty() && fraction.bytes().all(|digit| digit == b'0')
            });
        return midnight.then_some((24, 0, Decimal::ZERO));
    }
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let hour = parse_two_digits(parts[0])?;
    let minute = parse_two_digits(parts[1])?;
    // Seconds may carry a fraction, but must have two integral digits and at
    // least one fractional digit after `.`.
    let seconds_text = parts[2];
    let integral = match seconds_text.split_once('.') {
        Some((int_part, frac_part)) => {
            if frac_part.is_empty() || !frac_part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            int_part
        }
        None => seconds_text,
    };
    if integral.len() != 2 || !integral.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Rounding excess digits could make two different times compare equal.
    // Trailing fractional zeros need no extra precision.
    let digits = if integral == seconds_text {
        integral
    } else {
        seconds_text.trim_end_matches('0').trim_end_matches('.')
    };
    let second = Decimal::from_str_exact(digits).ok()?;

    if hour > 23 || minute > 59 || second >= Decimal::from(60) {
        return None;
    }
    Some((hour, minute, second))
}

/// Whether a year, month and day form a real calendar date.
fn is_valid_civil(year: i64, month: u32, day: u32) -> bool {
    if !(1..=12).contains(&month) || day < 1 {
        return false;
    }
    day <= days_in_month(year, month)
}

/// Advances a valid civil date across midnight without converting it to an instant.
fn next_day(year: i64, month: u32, day: u32) -> Option<(i64, u32, u32)> {
    if day < days_in_month(year, month) {
        Some((year, month, day + 1))
    } else if month < 12 {
        Some((year, month + 1, 1))
    } else {
        Some((year.checked_add(1)?, 1, 1))
    }
}

/// The number of days in a month, honouring the Gregorian leap rule.
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// The proleptic Gregorian leap year rule.
fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days from 1970-01-01 to the given civil date.
///
/// Howard Hinnant's `days_from_civil`, which is exact for the proleptic
/// Gregorian calendar. `None` when the day count does not fit an `i64`,
/// which only a year within a few hundred of `i64::MAX` days can cause.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "RCA-EXC-2: the arithmetic is done in i128. |year| is at most 2^63 and month and day \
              are below 2^32, so every intermediate is below 2^75 in magnitude and cannot \
              overflow; the divisors are non-zero constants. The result is narrowed with \
              try_from"
)]
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let year = i128::from(year) - i128::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i128::from(month);
    let day = i128::from(day);
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    i64::try_from(era * 146_097 + day_of_era - 719_468).ok()
}

/// The civil date a day count denotes, inverting [`days_from_civil`].
///
/// `None` when the date does not fit the `(i64, u32, u32)` it is returned as,
/// which no `i64` day count can cause: the year is about a 365th of the days.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "RCA-EXC-2: the arithmetic is done in i128. |days| is at most 2^63, so every \
              intermediate is below 2^64 in magnitude and cannot overflow; the divisors are \
              non-zero constants. The results are narrowed with try_from"
)]
fn civil_from_days(days: i64) -> Option<(i64, u32, u32)> {
    let days = i128::from(days) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    i64::try_from(year)
        .ok()
        .zip(u32::try_from(month).ok())
        .zip(u32::try_from(day).ok())
        .map(|((year, month), day)| (year, month, day))
}

/// Builds a value from seconds since the Unix epoch, in UTC.
///
/// Each kind keeps only the components it has, and zeroes the rest. A date
/// with the time of day still attached would not equal the same date written
/// out — the very comparison the type exists for.
///
/// `None` when `seconds` is not finite, or its day count does not convert
/// exactly: an instant that cannot be placed on the calendar is unknown.
#[must_use]
pub fn from_unix_seconds(kind: TemporalKind, seconds: f64) -> Option<Temporal> {
    let mut days = (seconds / 86_400.0).floor();
    let mut rest = seconds - days * 86_400.0;
    // Tiny negative offsets (e.g. -1e-13) round `rest` up to 86_400.0; carry
    // into the next day so `hour` never reaches 24.
    if rest >= 86_400.0 {
        days += 1.0;
        rest = 0.0;
    }
    let date = numeric::f64_to_i64(days).and_then(civil_from_days);
    let hour =
        numeric::f64_to_i64((rest / 3_600.0).floor()).and_then(|hour| u32::try_from(hour).ok());
    let minute = numeric::f64_to_i64(((rest % 3_600.0) / 60.0).floor())
        .and_then(|minute| u32::try_from(minute).ok());
    let ((year, month, day), (hour, minute)) = date.zip(hour.zip(minute))?;
    let second = rest % 60.0;

    Some(match kind {
        // A date has no time of day.
        TemporalKind::Date => Temporal::from_utc(kind, year, month, day, 0, 0, 0.0),
        TemporalKind::DateTime => Temporal::from_utc(kind, year, month, day, hour, minute, second),
        // A time has no date. The reference day is the one `parse_time` uses,
        // so a parsed time and a generated one are on the same footing.
        TemporalKind::Time => Temporal::from_utc(
            kind,
            TIME_REFERENCE.0,
            TIME_REFERENCE.1,
            TIME_REFERENCE.2,
            hour,
            minute,
            second,
        ),
    })
}

fn from_local_minutes_and_seconds(
    kind: TemporalKind,
    local_minutes: i128,
    second: Decimal,
    offset_minutes: Option<i32>,
) -> Option<Temporal> {
    // Callers start from a day count below 2^53 and move it by at most
    // i64::MAX minutes, so the day count fits an i64 and has a date.
    let days = i64::try_from(local_minutes.div_euclid(1_440))
        .expect("a day count within i64 minutes of an exact one fits an i64");
    let _ = numeric::i64_to_f64(days)?;
    let day_minutes =
        u32::try_from(local_minutes.rem_euclid(1_440)).expect("a minute of the day is below 1440");
    let (year, month, day) = civil_from_days(days).expect("every i64 day count has a date");
    let hour = day_minutes / 60;
    let minute = day_minutes % 60;
    Some(match kind {
        TemporalKind::Date => Temporal {
            kind,
            year,
            month,
            day,
            hour: 0,
            minute: 0,
            second: 0.0,
            exact_second: Some(Decimal::ZERO),
            offset_minutes,
        },
        TemporalKind::DateTime => Temporal {
            kind,
            year,
            month,
            day,
            hour,
            minute,
            second: decimal::to_f64(second),
            exact_second: Some(second),
            offset_minutes,
        },
        TemporalKind::Time => Temporal {
            kind,
            year: TIME_REFERENCE.0,
            month: TIME_REFERENCE.1,
            day: TIME_REFERENCE.2,
            hour,
            minute,
            second: decimal::to_f64(second),
            exact_second: Some(second),
            offset_minutes,
        },
    })
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss)] // Day counts in tests are tiny.
mod tests {
    use super::*;

    #[test]
    fn adding_seconds_carries_at_most_one_minute_and_refuses_the_unrepresentable() {
        let midnight = Temporal::parse("2026-12-07T00:00:00Z", TemporalKind::DateTime).unwrap();
        // A remainder so small that adding a minute as a double rounds to 60.
        let earlier = add_seconds(&midnight, -1e-17).unwrap();
        assert_eq!(
            earlier.to_lexical(),
            "2026-12-06T23:59:59.99999999999999999Z"
        );
        assert!(add_seconds(&midnight, -1e-28).is_none());
        assert!(add_seconds(&midnight, f64::NAN).is_none());
        assert!(add_seconds(&midnight, f64::INFINITY).is_none());
        // More minutes than an i64 holds.
        assert!(add_seconds(&midnight, 1e30).is_none());
        // A day count past 2^53 has no exact place on the calendar.
        let far = Temporal {
            year: 24_000_000_000_000,
            ..midnight
        };
        assert!(add_seconds(&far, 0.0).is_some());
        assert!(add_seconds(&far, 5e20).is_none());
    }

    #[test]
    fn a_tiny_negative_unix_time_is_midnight_not_hour_24() {
        let instant = from_unix_seconds(TemporalKind::DateTime, -1e-13).unwrap();
        assert_eq!((instant.year(), instant.hour()), (1970, 0));
    }

    #[test]
    fn parses_a_date() {
        let d = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
        assert_eq!((d.year(), d.month(), d.day()), (2026, 8, 21));
        assert_eq!(d.offset_minutes(), None);
    }

    #[test]
    fn parses_a_date_time_with_fractional_seconds() {
        let d = Temporal::parse("2026-08-21T10:30:05.25Z", TemporalKind::DateTime).unwrap();
        assert_eq!((d.hour(), d.minute()), (10, 30));
        assert!((d.second() - 5.25).abs() < f64::EPSILON);
        assert_eq!(d.offset_minutes(), Some(0));
    }

    #[test]
    fn parses_a_time() {
        let t = Temporal::parse("23:59:59", TemporalKind::Time).unwrap();
        assert_eq!((t.hour(), t.minute()), (23, 59));
        let zeros = "0".repeat(28);
        assert_eq!(
            Temporal::parse(&format!("23:59:59.{zeros}0"), TemporalKind::Time).unwrap(),
            t
        );
        assert!(Temporal::parse(&format!("23:59:59.{zeros}1"), TemporalKind::Time).is_err());
    }

    #[test]
    fn parses_timezone_offsets() {
        let plus = Temporal::parse("2026-08-21+01:30", TemporalKind::Date).unwrap();
        assert_eq!(plus.offset_minutes(), Some(90));
        let minus = Temporal::parse("2026-08-21-05:00", TemporalKind::Date).unwrap();
        assert_eq!(minus.offset_minutes(), Some(-300));
    }

    #[test]
    fn an_offset_shifts_the_instant() {
        // The same wall time at two offsets is two different instants.
        let utc = Temporal::parse("2026-08-21T00:00:00Z", TemporalKind::DateTime).unwrap();
        let ahead = Temporal::parse("2026-08-21T00:00:00+01:00", TemporalKind::DateTime).unwrap();
        assert!(ahead < utc);
        assert!(
            (utc.to_seconds().unwrap() - ahead.to_seconds().unwrap() - 3600.0).abs() < f64::EPSILON
        );
    }

    #[test]
    fn adjusting_a_date_can_roll_it_to_an_adjacent_day() {
        // The worked example from the F&O spec's own reference material:
        // 2002-03-07-07:00, adjusted to -PT10H, rolls back to 2002-03-06.
        let date = Temporal::parse("2002-03-07-07:00", TemporalKind::Date).unwrap();
        let adjusted = adjust_to_timezone(&date, Some(-600)).unwrap();
        assert_eq!(
            (adjusted.year(), adjusted.month(), adjusted.day()),
            (2002, 3, 6)
        );
        assert_eq!(adjusted.offset_minutes(), Some(-600));
    }

    #[test]
    fn adjusting_a_time_wraps_within_its_reference_day() {
        // 10:00:00-07:00, adjusted to -PT10H, becomes 07:00:00-10:00.
        let time = Temporal::parse("10:00:00-07:00", TemporalKind::Time).unwrap();
        let adjusted = adjust_to_timezone(&time, Some(-600)).unwrap();
        assert_eq!((adjusted.hour(), adjusted.minute()), (7, 0));
        assert_eq!(adjusted.offset_minutes(), Some(-600));
    }

    #[test]
    fn adjusting_preserves_the_instant() {
        let dt = Temporal::parse("2026-08-21T09:00:00+02:00", TemporalKind::DateTime).unwrap();
        let adjusted = adjust_to_timezone(&dt, Some(-300)).unwrap();
        assert!((dt.to_seconds().unwrap() - adjusted.to_seconds().unwrap()).abs() < f64::EPSILON);
        assert_eq!(adjusted.offset_minutes(), Some(-300));
    }

    #[test]
    fn adjusting_a_timezone_less_value_attaches_without_converting() {
        let dt = Temporal::parse("2026-08-21T09:00:00", TemporalKind::DateTime).unwrap();
        let adjusted = adjust_to_timezone(&dt, Some(-300)).unwrap();
        assert_eq!((adjusted.hour(), adjusted.minute()), (9, 0));
        assert_eq!(adjusted.offset_minutes(), Some(-300));
    }

    #[test]
    fn adjusting_to_no_timezone_strips_it_without_converting() {
        let dt = Temporal::parse("2026-08-21T09:00:00+02:00", TemporalKind::DateTime).unwrap();
        let adjusted = adjust_to_timezone(&dt, None).unwrap();
        assert_eq!((adjusted.hour(), adjusted.minute()), (9, 0));
        assert_eq!(adjusted.offset_minutes(), None);
    }

    #[test]
    fn rejects_impossible_dates() {
        for bad in [
            "2026-02-30",
            "2026-13-01",
            "2026-00-01",
            "2026-01-00",
            "2025-02-29",
            "not-a-date",
            "2026-8-21",
            "20aa-01-01",
            "2026-aa-01",
            "2026-01-aa",
            "2026-aa-01Z",
            "",
        ] {
            assert!(
                Temporal::parse(bad, TemporalKind::Date).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn accepts_leap_days_only_in_leap_years() {
        assert!(Temporal::parse("2024-02-29", TemporalKind::Date).is_ok());
        assert!(Temporal::parse("2000-02-29", TemporalKind::Date).is_ok());
        assert!(Temporal::parse("1900-02-29", TemporalKind::Date).is_err());
        assert!(Temporal::parse("2023-02-29", TemporalKind::Date).is_err());
    }

    #[test]
    fn rejects_impossible_times() {
        for bad in [
            "25:00:00",
            "10:60:00",
            "10:00:60",
            "24:00:01",
            "1:00:00",
            "aa:00:00",
            "00:aa:00",
            "00:00:aa",
            "10:00:00+aa:00",
            "10:00:00+01:aa",
        ] {
            assert!(
                Temporal::parse(bad, TemporalKind::Time).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn orders_dates() {
        let a = Temporal::parse("2020-01-01", TemporalKind::Date).unwrap();
        let b = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
        assert!(a < b);
        assert!(b > a);
        assert_eq!(
            a,
            Temporal::parse("2020-01-01", TemporalKind::Date).unwrap()
        );
    }

    #[test]
    fn civil_conversion_round_trips() {
        for (year, month, day) in [
            (1970, 1, 1),
            (2026, 8, 21),
            (1900, 2, 28),
            (2000, 2, 29),
            (1, 1, 1),
            (-44, 3, 15),
        ] {
            let days = days_from_civil(year, month, day).unwrap();
            assert_eq!(
                civil_from_days(days).unwrap(),
                (year, month, day),
                "{year}-{month}-{day}"
            );
        }
    }

    #[test]
    fn the_epoch_is_day_zero() {
        assert_eq!(days_from_civil(1970, 1, 1), Some(0));
        assert_eq!(civil_from_days(0), Some((1970, 1, 1)));
    }

    #[test]
    fn builds_from_unix_seconds() {
        let d = from_unix_seconds(TemporalKind::DateTime, 0.0).unwrap();
        assert_eq!((d.year(), d.month(), d.day()), (1970, 1, 1));
        assert_eq!((d.hour(), d.minute()), (0, 0));

        // 2026-08-21T12:00:00Z
        let seconds = days_from_civil(2026, 8, 21).unwrap() as f64 * 86_400.0 + 43_200.0;
        let d = from_unix_seconds(TemporalKind::DateTime, seconds).unwrap();
        assert_eq!((d.year(), d.month(), d.day()), (2026, 8, 21));
        assert_eq!(d.hour(), 12);
    }

    #[test]
    fn a_generated_date_has_no_time_of_day() {
        // Otherwise `current-date()` would not equal the same date written
        // out, which is the comparison the type exists for.
        let noon = days_from_civil(2026, 8, 21).unwrap() as f64 * 86_400.0 + 43_200.0;
        let generated = from_unix_seconds(TemporalKind::Date, noon).unwrap();
        let written = Temporal::parse("2026-08-21Z", TemporalKind::Date).unwrap();
        assert_eq!(generated, written);
        assert_eq!(generated.hour(), 0);
    }

    #[test]
    fn a_generated_time_sits_on_the_reference_day() {
        let noon = days_from_civil(2026, 8, 21).unwrap() as f64 * 86_400.0 + 43_200.0;
        let generated = from_unix_seconds(TemporalKind::Time, noon).unwrap();
        let written = Temporal::parse("12:00:00Z", TemporalKind::Time).unwrap();
        assert_eq!(generated, written);
    }

    #[test]
    fn lexical_form_round_trips() {
        for (text, kind) in [
            ("2026-08-21Z", TemporalKind::Date),
            ("2026-08-21T10:30:05Z", TemporalKind::DateTime),
            ("10:30:05Z", TemporalKind::Time),
            ("2026-08-21+01:30", TemporalKind::Date),
        ] {
            let parsed = Temporal::parse(text, kind).unwrap();
            assert_eq!(parsed.to_lexical(), text);
        }
    }

    #[test]
    fn lexical_edges_cover_fractional_seconds_negative_years_and_zero_offsets() {
        let fractional =
            Temporal::parse("2026-08-21T10:30:05.25-01:30", TemporalKind::DateTime).unwrap();
        assert_eq!(fractional.to_string(), "2026-08-21T10:30:05.25-01:30");
        assert_eq!(
            Temporal::parse("-0044-03-15", TemporalKind::Date)
                .unwrap()
                .to_lexical(),
            "-0044-03-15"
        );
        assert!(Temporal::parse("10:00:00+15:00", TemporalKind::Time).is_err());
        assert!(Temporal::parse("+01:00", TemporalKind::Time).is_err());
        assert!(Temporal::parse("badT10:00:00", TemporalKind::DateTime).is_err());
        assert!(Temporal::parse("2026-08-21Tbad", TemporalKind::DateTime).is_err());
        assert!(Temporal::parse("10:00:0x", TemporalKind::Time).is_err());
        assert!(Temporal::parse("10:00:00.0.0", TemporalKind::Time).is_err());
        assert_eq!(days_in_month(2026, 13), 0);
    }

    #[test]
    fn parse_any_picks_the_right_type() {
        assert_eq!(
            Temporal::parse_any("2026-08-21").unwrap().kind(),
            TemporalKind::Date
        );
        assert_eq!(
            Temporal::parse_any("2026-08-21T10:00:00").unwrap().kind(),
            TemporalKind::DateTime
        );
        assert_eq!(
            Temporal::parse_any("10:00:00").unwrap().kind(),
            TemporalKind::Time
        );
        assert!(Temporal::parse_any("nonsense").is_none());
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss)]
mod duration_tests {
    use super::*;

    #[test]
    fn parses_day_time_durations() {
        let d = Duration::parse("P90D", DurationKind::DayTime).unwrap();
        assert_eq!(d.to_seconds(), 90.0 * 86_400.0);

        let d = Duration::parse("P1DT2H30M15S", DurationKind::DayTime).unwrap();
        assert_eq!(d.to_seconds(), 86_400.0 + 7_200.0 + 1_800.0 + 15.0);

        let d = Duration::parse("PT90M", DurationKind::DayTime).unwrap();
        assert_eq!(d.to_seconds(), 5_400.0);
    }

    #[test]
    fn parses_year_month_durations() {
        assert_eq!(
            Duration::parse("P1Y6M", DurationKind::YearMonth)
                .unwrap()
                .to_months(),
            18
        );
        assert_eq!(
            Duration::parse("P3M", DurationKind::YearMonth)
                .unwrap()
                .to_months(),
            3
        );
        assert_eq!(
            Duration::parse("P2Y", DurationKind::YearMonth)
                .unwrap()
                .to_months(),
            24
        );
    }

    #[test]
    fn m_means_months_before_the_t_and_minutes_after_it() {
        // The one genuinely ambiguous letter in the lexical form.
        assert_eq!(
            Duration::parse("P1M", DurationKind::YearMonth)
                .unwrap()
                .to_months(),
            1
        );
        assert_eq!(
            Duration::parse("PT1M", DurationKind::DayTime)
                .unwrap()
                .to_seconds(),
            60.0
        );
    }

    #[test]
    fn parses_negative_durations() {
        assert_eq!(
            Duration::parse("-P1D", DurationKind::DayTime)
                .unwrap()
                .to_seconds(),
            -86_400.0
        );
        assert!(Duration::parse("-P1D", DurationKind::DayTime)
            .unwrap()
            .is_negative());
        assert_eq!(
            Duration::parse("-P6M", DurationKind::YearMonth)
                .unwrap()
                .to_months(),
            -6
        );
    }

    #[test]
    fn each_subtype_rejects_the_others_fields() {
        // A dayTimeDuration has no months, and a yearMonthDuration no days.
        assert!(Duration::parse("P1M", DurationKind::DayTime).is_err());
        assert!(Duration::parse("P1D", DurationKind::YearMonth).is_err());
        assert!(Duration::parse("P1Y", DurationKind::DayTime).is_err());
    }

    #[test]
    fn rejects_malformed_durations() {
        for bad in [
            "", "P", "1D", "PD", "P1X", "PT", "P1DT", "P1M1Y", "PT1S1H", "P1", "PT1..2S",
        ] {
            assert!(
                Duration::parse(bad, DurationKind::DayTime).is_err()
                    && Duration::parse(bad, DurationKind::YearMonth).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn orders_durations_of_the_same_subtype() {
        let short = Duration::parse("P1D", DurationKind::DayTime).unwrap();
        let long = Duration::parse("P90D", DurationKind::DayTime).unwrap();
        assert!(short < long);
        assert_eq!(
            short,
            Duration::parse("PT24H", DurationKind::DayTime).unwrap()
        );
    }

    #[test]
    fn durations_of_different_subtypes_are_incomparable() {
        // Whether a month exceeds thirty days has no answer.
        let months = Duration::from_months(1);
        let days = Duration::from_seconds(30.0 * 86_400.0);
        assert!(months.partial_cmp(&days).is_none());
        assert_ne!(months, days);
    }

    #[test]
    fn lexical_form_round_trips() {
        for (text, kind) in [
            ("P90D", DurationKind::DayTime),
            ("P1DT2H30M15S", DurationKind::DayTime),
            ("-P1D", DurationKind::DayTime),
            ("P1Y6M", DurationKind::YearMonth),
            ("P3M", DurationKind::YearMonth),
        ] {
            let parsed = Duration::parse(text, kind).unwrap();
            assert_eq!(parsed.to_lexical(), text, "{text}");
        }
    }

    #[test]
    fn duration_lexical_edges_cover_zero_fractional_and_display_forms() {
        assert_eq!(Duration::from_seconds(f64::NAN).to_lexical(), "PTNaNS");
        assert_ne!(Duration::from_seconds(1e-40), Duration::from_seconds(0.0));
        assert_ne!(
            Duration::from_seconds(f64::NAN),
            Duration::from_seconds(0.0)
        );
        assert_eq!(Duration::from_seconds(0.0).to_lexical(), "PT0S");
        assert_eq!(Duration::from_seconds(0.5).to_lexical(), "PT0.5S");
        assert_eq!(Duration::from_seconds(3_600.0).to_lexical(), "PT1H");
        assert_eq!(Duration::from_months(12).to_string(), "P1Y");
        assert!(duration_totals(&[("1", 'X')], &[], false).is_none());
        assert!(duration_totals(&[], &[("1", 'X')], false).is_none());
    }

    #[test]
    fn adding_months_clamps_the_day() {
        // XML Schema requires the clamp rather than an overflow into March.
        let january = Temporal::parse("2026-01-31", TemporalKind::Date).unwrap();
        assert_eq!(add_months(&january, 1).unwrap().to_lexical(), "2026-02-28");

        let leap = Temporal::parse("2024-01-31", TemporalKind::Date).unwrap();
        assert_eq!(add_months(&leap, 1).unwrap().to_lexical(), "2024-02-29");
    }

    #[test]
    fn adding_months_crosses_years_in_both_directions() {
        let date = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
        assert_eq!(add_months(&date, 12).unwrap().to_lexical(), "2027-08-21");
        assert_eq!(add_months(&date, -12).unwrap().to_lexical(), "2025-08-21");
        assert_eq!(add_months(&date, 5).unwrap().to_lexical(), "2027-01-21");
        assert_eq!(add_months(&date, -8).unwrap().to_lexical(), "2025-12-21");
    }

    #[test]
    fn adding_seconds_moves_a_date() {
        let date = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
        assert_eq!(
            add_seconds(&date, 86_400.0).unwrap().to_lexical(),
            "2026-08-22"
        );
        assert_eq!(
            add_seconds(&date, -86_400.0).unwrap().to_lexical(),
            "2026-08-20"
        );
    }

    // RCA-TEST-2: each refusal and fallback at the first failing input.

    #[test]
    fn calendar_arithmetic_refuses_a_year_whose_day_count_does_not_fit() {
        assert!(days_from_civil(2026, 8, 21).is_some());
        // 2^63 / 146_097 eras of 400 years: far above any real year.
        assert_eq!(days_from_civil(i64::MAX, 3, 1), None);
        assert_eq!(days_from_civil(i64::MIN, 3, 1), None);
        // Every `i64` day count has a date: the year is about a 365th of the days, so it
        // fits an `i64`, and the arithmetic is in `i128`, so `days + 719_468` cannot overflow.
        assert!(civil_from_days(i64::MAX).is_some());
        assert!(civil_from_days(i64::MAX - 719_467).is_some());
        assert!(civil_from_days(i64::MIN).is_some());
        // The two directions agree where both are defined.
        let (year, month, day) = civil_from_days(i64::MAX).unwrap();
        assert_eq!(days_from_civil(year, month, day), Some(i64::MAX));
    }

    #[test]
    fn adding_months_refuses_a_year_that_does_not_fit() {
        let date = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
        // The sum is taken in `i128`, so the largest month count still lands on a year that fits.
        assert!(add_months(&date, i64::MAX).is_some());
        assert!(add_months(&date, i64::MIN).is_some());
        // The first failing input: the last month of the last year, and one more month.
        let last = Temporal::from_utc(TemporalKind::Date, i64::MAX, 12, 1, 0, 0, 0.0);
        assert!(add_months(&last, 0).is_some());
        assert!(add_months(&last, 1).is_none());
        let first = Temporal::from_utc(TemporalKind::Date, i64::MIN, 1, 1, 0, 0, 0.0);
        assert!(add_months(&first, 0).is_some());
        assert!(add_months(&first, -1).is_none());
    }

    #[test]
    fn a_duration_field_that_does_not_fit_is_invalid_not_clamped() {
        assert!(duration_totals(&[("100000000000000000", 'Y')], &[], false).is_some());
        // 1e18 years is 1.2e19 months, the first power of ten past i64::MAX.
        assert!(duration_totals(&[("1000000000000000000", 'Y')], &[], false).is_none());
        assert!(duration_totals(&[("10000000000000000000", 'M')], &[], false).is_none());
        // A year or month count is a whole number; only seconds may carry a fraction.
        assert!(duration_totals(&[("1.5", 'Y')], &[], false).is_none());
        assert!(duration_totals(&[("NaN", 'M')], &[], false).is_none());
        assert!(duration_totals(&[("NaN", 'Y')], &[], false).is_none());
        // The year and month counts each fit, and their sum does not.
        assert!(duration_totals(
            &[("700000000000000000", 'Y'), ("9000000000000000000", 'M')],
            &[],
            false
        )
        .is_none());
        assert!(duration_totals(
            &[("700000000000000000", 'Y'), ("100000000000000000", 'M')],
            &[],
            true
        )
        .is_some());
        assert_eq!(
            duration_totals(&[("1", 'Y'), ("2", 'M')], &[], true),
            Some((-14, Decimal::ZERO))
        );
        assert!(Duration::parse("P1.5Y", DurationKind::YearMonth).is_err());
        assert!(Duration::parse("P9999999999999999999Y", DurationKind::YearMonth).is_err());
        assert_eq!(
            Duration::parse("P1Y2M", DurationKind::YearMonth)
                .unwrap()
                .to_months(),
            14
        );
    }

    #[test]
    fn an_instant_too_far_from_the_epoch_is_unknown_not_zero() {
        let far = Temporal::from_utc(TemporalKind::Date, i64::MAX, 1, 1, 0, 0, 0.0);
        assert_eq!(far.to_seconds(), None);
        let near = Temporal::parse("2026-08-21", TemporalKind::Date).unwrap();
        assert_eq!(near.compare_in(&far, 0), None);
        assert_eq!(near.partial_cmp(&far), None);
        assert_eq!(adjust_to_timezone(&far, Some(60)), None);
        // A day count just below 2^53 is still exact.
        let limit = Temporal::from_utc(TemporalKind::Date, 24_660_000_000_000, 1, 1, 0, 0, 0.0);
        assert!(limit.to_seconds().is_some());
    }

    #[test]
    fn an_instant_with_no_exact_seconds_is_refused_by_every_operation_on_it() {
        // Within `i64` years but past 2^53 days: the day count has no exact `f64`.
        let distant = Temporal::from_utc(
            TemporalKind::DateTime,
            1_000_000_000_000_000,
            1,
            1,
            0,
            0,
            0.0,
        );
        let near = Temporal::parse("2026-08-21T00:00:00Z", TemporalKind::DateTime).unwrap();
        assert_eq!(distant.to_seconds(), None);
        assert_eq!(distant.to_seconds_in(60), None);
        assert_eq!(distant.compare_in(&near, 0), None);
        assert_eq!(near.compare_in(&distant, 0), None);
        assert_eq!(distant.partial_cmp(&near), None);
        assert_eq!(near.partial_cmp(&distant), None);
        assert_eq!(add_seconds(&distant, 1.0), None);
        assert_eq!(adjust_to_timezone(&distant, Some(60)), None);
        // Removing a timezone reads no instant, so it needs no exact seconds.
        let local = Temporal::from_utc(TemporalKind::Date, i64::MAX, 1, 1, 0, 0, 0.0);
        assert!(adjust_to_timezone(&local, None).is_some());
        // A year that cannot be advanced is refused, not wrapped.
        assert_eq!(add_months(&local, 12), None);
    }

    #[test]
    fn duration_fields_must_be_in_order_and_each_appear_once() {
        assert!(Duration::parse("P1Y1Y", DurationKind::YearMonth).is_err());
        assert!(Duration::parse("P1M1Y", DurationKind::YearMonth).is_err());
        assert!(Duration::parse("-P1Y2M", DurationKind::YearMonth)
            .unwrap()
            .is_negative());
        // Both fields fit; their sum does not.
        assert!(Duration::parse(
            "P700000000000000000Y9000000000000000000M",
            DurationKind::YearMonth
        )
        .is_err());
        assert!(Duration::parse("P1.5M", DurationKind::YearMonth).is_err());
    }

    #[test]
    fn from_unix_seconds_refuses_what_has_no_calendar_date() {
        assert!(from_unix_seconds(TemporalKind::DateTime, 0.0).is_some());
        assert!(from_unix_seconds(TemporalKind::DateTime, f64::NAN).is_none());
        assert!(from_unix_seconds(TemporalKind::DateTime, f64::INFINITY).is_none());
        assert!(from_unix_seconds(TemporalKind::DateTime, f64::NEG_INFINITY).is_none());
        // 2^63 days is the first day count that does not fit an `i64`.
        assert!(from_unix_seconds(TemporalKind::Date, 9.3e23).is_none());
        assert!(add_seconds(
            &Temporal::parse("2026-08-21", TemporalKind::Date).unwrap(),
            f64::NAN
        )
        .is_none());
    }

    #[test]
    fn a_timezone_tail_that_splits_a_multibyte_character_is_malformed_not_a_panic() {
        // The six-byte tail is `+aé00`: bytes 1..3 end inside `é`.
        assert_eq!(split_timezone("2026+aé00"), None);
        // The tail would start inside a character: no designator at all.
        assert_eq!(split_timezone("é12345"), Some(("é12345", None)));
        assert!(Temporal::parse("2026-01-01+aé00", TemporalKind::Date).is_err());
        assert_eq!(
            split_timezone("2026-01-01+14:00"),
            Some(("2026-01-01", Some(840)))
        );
        assert_eq!(split_timezone("2026-01-01-14:59"), None);
        for lexical in [
            "P1000000000000000000000000D",
            "PT100000000000000000000000000H",
            "PT1M79228162514264337593543950335S",
        ] {
            assert!(Duration::parse(lexical, DurationKind::DayTime).is_err());
        }
        assert!(duration_totals(&[("1e308", 'D')], &[], false).is_none());
        assert!(Temporal::parse("2020-04-30", TemporalKind::Date).is_ok());
    }
}
