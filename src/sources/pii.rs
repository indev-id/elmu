//! Guesses which columns hold personal data, so they start out masked. An admin can change each one.

const WORDS: &[&str] = &[
    "email", "mail", "phone", "mobile", "fax", "whatsapp", "ssn", "nik", "ktp", "npwp", "passport", "license", "licence", "tax",
    "birth", "dob", "birthday", "birthdate", "address", "street", "postcode", "zip", "zipcode", "latitude", "longitude", "geo",
    "iban", "bank", "account_number", "card", "cvv", "cvc", "salary", "wage", "payroll", "commission", "bonus", "income",
    "password", "passwd", "pwd", "secret", "token", "hash", "salt", "pin", "otp", "credential", "credentials", "private", "ip",
    "gender", "religion", "ethnicity", "race", "disability", "medical", "diagnosis", "health", "blood", "biometric", "fingerprint",
    "firstname", "lastname", "fullname", "surname", "username",
];
const PAIRS: &[&str] = &[
    "first_name", "last_name", "full_name", "middle_name", "maiden_name", "contact_name", "customer_name", "employee_name", "patient_name",
    "account_number", "account_no", "api_key", "access_key", "national_id", "id_number", "identity_number", "date_of", "credit_card",
];

pub fn looks_personal(column: &str) -> bool {
    let snake = snake(column);
    let padded = format!("_{snake}_");
    snake.split('_').any(|w| WORDS.contains(&w) || w.strip_suffix('s').is_some_and(|w| WORDS.contains(&w)))
        || PAIRS.iter().any(|p| padded.contains(&format!("_{p}_")))
}

/// `customerEmail`, `Customer-Email` and `customer_email` all become `customer_email`.
fn snake(s: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in s.chars() {
        if !c.is_alphanumeric() { if !out.ends_with('_') { out.push('_'); } lower = false; continue; }
        if c.is_uppercase() && lower { out.push('_'); }
        lower = c.is_lowercase() || c.is_numeric();
        out.extend(c.to_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::looks_personal as p;
    #[test]
    fn finds_personal_columns() {
        for c in ["email", "customerEmail", "PHONE", "work-phone", "birth_date", "first_name", "FirstName", "salary", "api_key", "bank_account", "client_ip", "emails"] { assert!(p(c), "{c}"); }
        for c in ["id", "total", "created_at", "product_name", "shipping_status", "quantity", "description", "postal_region", "pinned"] { assert!(!p(c), "{c}"); }
    }
}
