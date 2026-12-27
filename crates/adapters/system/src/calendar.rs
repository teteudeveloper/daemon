use jiff::{ToSpan, ZonedDateTime, civil::Date};

const WEEKDAYS: [&str; 7] = [
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
    "domingo",
];
const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calendar(Date);

impl Calendar {
    pub fn now() -> Self {
        Self(ZonedDateTime::now().date())
    }

    fn day(self, offset: i64) -> Date {
        self.0.saturating_add(offset.days())
    }

    pub fn weekday(self, offset: i64) -> &'static str {
        let weekday = self.day(offset).weekday().to_monday_zero_offset();
        WEEKDAYS[weekday.unsigned_abs() as usize % 7]
    }

    pub fn month(self) -> &'static str {
        month(self.0)
    }

    pub fn year(self) -> i16 {
        self.0.year()
    }

    fn describe(self, offset: i64) -> String {
        let date = self.day(offset);
        let day = match date.day() {
            1 => "primeiro".to_owned(),
            day => day.to_string(),
        };
        format!(
            "{}, {day} de {} de {}",
            self.weekday(offset),
            month(date),
            date.year()
        )
    }

    pub fn today(self) -> String {
        format!("Hoje é {}.", self.describe(0))
    }

    pub fn tomorrow(self) -> String {
        format!("Amanhã é {}.", self.describe(1))
    }

    pub fn yesterday(self) -> String {
        format!("Ontem foi {}.", self.describe(-1))
    }

    pub fn this_month(self) -> String {
        format!("Estamos em {} de {}.", self.month(), self.year())
    }

    pub fn this_year(self) -> String {
        format!("Estamos em {}.", self.year())
    }

    pub fn overview(self) -> String {
        format!("{} {} {}", self.today(), self.tomorrow(), self.yesterday())
    }
}

fn month(date: Date) -> &'static str {
    MONTHS[(date.month() - 1).unsigned_abs() as usize % 12]
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn days_are_told_across_months_and_years() {
        let calendar = Calendar(date(2026, 12, 31));
        assert_eq!(
            calendar.today(),
            "Hoje é quinta-feira, 31 de dezembro de 2026."
        );
        assert_eq!(
            calendar.tomorrow(),
            "Amanhã é sexta-feira, primeiro de janeiro de 2027."
        );
        assert_eq!(
            calendar.yesterday(),
            "Ontem foi quarta-feira, 30 de dezembro de 2026."
        );
        assert_eq!(calendar.this_month(), "Estamos em dezembro de 2026.");
        assert_eq!(calendar.this_year(), "Estamos em 2026.");
    }
}
