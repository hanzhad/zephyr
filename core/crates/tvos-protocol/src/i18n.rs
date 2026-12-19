use crate::types::LocaleCode;

pub const DEFAULT_LOCALE: LocaleCode = LocaleCode::Ru;
pub const SUPPORTED_LOCALES: [LocaleCode; 3] = [LocaleCode::Ru, LocaleCode::Uk, LocaleCode::En];

pub fn slavic_plural_form(n: i64) -> usize {
    let abs_n = n.unsigned_abs();
    let mod10 = abs_n % 10;
    let mod100 = abs_n % 100;
    if mod10 == 1 && mod100 != 11 {
        0
    } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
        1
    } else {
        2
    }
}

pub fn pluralize(locale: LocaleCode, n: i64, forms_pipe_delimited: &str) -> String {
    let parts: Vec<&str> = forms_pipe_delimited.split('|').collect();
    let chosen = match locale {
        LocaleCode::En => {
            let idx = if n.unsigned_abs() == 1 { 0 } else { 1 };
            parts
                .get(idx)
                .or_else(|| parts.last())
                .copied()
                .unwrap_or(forms_pipe_delimited)
        }
        LocaleCode::Ru | LocaleCode::Uk => {
            let idx = slavic_plural_form(n);
            parts
                .get(idx)
                .or_else(|| parts.last())
                .copied()
                .unwrap_or(forms_pipe_delimited)
        }
    };
    chosen.replace("{n}", &n.to_string())
}
