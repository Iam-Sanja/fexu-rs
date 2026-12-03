//! Typed forms independent of database tables.
//!
//! Field rules come from `fexu_core`. HTML is escaped and unknown fields are rejected.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use fexu_core::{
    format_decimal, parse_bool, parse_date, parse_datetime_local, parse_datetime_utc,
    parse_decimal, parse_i64, parse_time, parse_uuid, text_code, AdminFieldMeta, ColumnKind,
    ColumnSpec,
};
use fexu_storage::Storage;
use std::collections::BTreeMap;

mod media;
mod timezone;
mod uploads;
pub use media::{
    bind_media, bind_media_parts, bind_model_media, create_media_model, delete_media_model,
    finish_media, finish_reserved_media, read_media_parts, render_media_field, update_media_model,
    MediaField, MediaFinishError, MediaPart, MediaParts, MediaView, ReservedMediaFinishError,
};
pub use timezone::{
    canonical_utc, datetime_fold_name, optional_datetime_in_zone, prepare_model_datetimes,
    render_datetime_local, required_datetime_in_zone, Fold, LocalDateTimeInput, Zone,
};
pub use uploads::media_field_errors;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldFailure {
    pub field: String,
    pub code: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormErrors {
    pub fields: Vec<FieldFailure>,
}

impl FormErrors {
    pub fn push(&mut self, field: impl Into<String>, code: &'static str) {
        self.fields.push(FieldFailure {
            field: field.into(),
            code,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub fn for_field(&self, name: &str) -> Option<&'static str> {
        self.fields
            .iter()
            .find(|failure| failure.field == name)
            .map(|failure| failure.code)
    }

    /// Form-level code. The empty field name stays readable through [`Self::for_field`].
    pub fn push_form(&mut self, code: &'static str) {
        self.push("", code);
    }

    pub fn form_error(&self) -> Option<&'static str> {
        self.for_field("")
    }

    pub fn field_errors(&self) -> impl Iterator<Item = &FieldFailure> {
        self.fields
            .iter()
            .filter(|failure| !failure.field.is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormValues {
    values: BTreeMap<String, String>,
    repeated: BTreeMap<String, Vec<String>>,
}

impl FormValues {
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name = name.into();
        self.repeated.remove(&name);
        self.values.insert(name, value.into());
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// Every posted value. A field without repeated values returns the single value.
    pub fn get_all(&self, name: &str) -> Vec<&str> {
        if let Some(values) = self.repeated.get(name) {
            return values.iter().map(String::as_str).collect();
        }
        self.get(name).into_iter().collect()
    }

    pub fn set_all(
        &mut self,
        name: impl Into<String>,
        values: impl IntoIterator<Item = impl Into<String>>,
    ) {
        let name = name.into();
        self.repeated.remove(&name);
        self.values.remove(&name);
        let mut values = values.into_iter().map(Into::into).collect::<Vec<_>>();
        if values.is_empty() {
            return;
        }
        if values.len() == 1 {
            self.values.insert(name, values.pop().unwrap_or_default());
            return;
        }
        for value in values {
            self.push_repeat(name.clone(), value);
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// `application/x-www-form-urlencoded`. Extra fields remain available to `reject_unknown`.
    pub fn parse_urlencoded(body: &str) -> Result<Self, FormErrors> {
        if body.len() > 65_536 {
            let mut errors = FormErrors::default();
            errors.push("", "request.rejected");
            return Err(errors);
        }
        let mut values = Self::default();
        if body.is_empty() {
            return Ok(values);
        }
        for pair in body.split('&') {
            let (raw_name, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
            let name = decode(raw_name);
            let value = decode(raw_value);
            if !valid_field_name(&name) {
                let mut errors = FormErrors::default();
                errors.push(&name, "validation.invalid_type");
                return Err(errors);
            }
            if values.values.contains_key(&name) {
                let mut errors = FormErrors::default();
                errors.push(&name, "validation.duplicate");
                return Err(errors);
            }
            values.insert(name, value);
        }
        Ok(values)
    }

    pub fn remove(&mut self, name: &str) -> Option<String> {
        self.repeated.remove(name);
        self.values.remove(name)
    }

    /// Like [`Self::parse_urlencoded`], except names in `multiple` may repeat.
    ///
    /// Every other repeated name is still `validation.duplicate`. Nothing is kept
    /// from a rejected duplicate.
    pub fn parse_urlencoded_multi(body: &str, multiple: &[&str]) -> Result<Self, FormErrors> {
        if body.len() > 65_536 {
            let mut errors = FormErrors::default();
            errors.push("", "request.rejected");
            return Err(errors);
        }
        let mut values = Self::default();
        if body.is_empty() {
            return Ok(values);
        }
        for pair in body.split('&') {
            let (raw_name, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
            let name = decode(raw_name);
            let value = decode(raw_value);
            if !valid_field_name(&name) {
                let mut errors = FormErrors::default();
                errors.push(&name, "validation.invalid_type");
                return Err(errors);
            }
            if multiple.contains(&name.as_str()) {
                values.push_repeat(name, value);
            } else if values.values.contains_key(&name) {
                let mut errors = FormErrors::default();
                errors.push(&name, "validation.duplicate");
                return Err(errors);
            } else {
                values.insert(name, value);
            }
        }
        Ok(values)
    }

    fn push_repeat(&mut self, name: String, value: String) {
        if !self.values.contains_key(&name) {
            self.values.insert(name.clone(), value.clone());
        }
        self.repeated.entry(name).or_default().push(value);
    }

    /// Flat JSON object. Nested values and duplicate keys are rejected.
    pub fn parse_json(body: &str) -> Result<Self, FormErrors> {
        if body.len() > 65_536 {
            let mut errors = FormErrors::default();
            errors.push("", "request.rejected");
            return Err(errors);
        }
        if let Some(name) = duplicate_json_key(body) {
            let mut errors = FormErrors::default();
            errors.push(name, "validation.duplicate");
            return Err(errors);
        }
        let parsed = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(body)
            .map_err(|_| {
                let mut errors = FormErrors::default();
                errors.push("", "validation.invalid_type");
                errors
            })?;
        let mut values = Self::default();
        for (name, value) in parsed {
            if !valid_field_name(&name) {
                let mut errors = FormErrors::default();
                errors.push(&name, "validation.invalid_type");
                return Err(errors);
            }
            let text = match value {
                serde_json::Value::String(text) => text,
                serde_json::Value::Number(number) => number.to_string(),
                serde_json::Value::Bool(flag) => {
                    if flag {
                        "true".to_owned()
                    } else {
                        "false".to_owned()
                    }
                }
                serde_json::Value::Null => String::new(),
                _ => {
                    let mut errors = FormErrors::default();
                    errors.push(name, "validation.invalid_type");
                    return Err(errors);
                }
            };
            values.insert(name, text);
        }
        Ok(values)
    }

    /// Like [`Self::parse_json`], except a JSON array is accepted for `multiple`.
    ///
    /// Duplicate object keys remain `validation.duplicate`. An array on any other
    /// name is `validation.invalid_type`.
    pub fn parse_json_multi(body: &str, multiple: &[&str]) -> Result<Self, FormErrors> {
        if body.len() > 65_536 {
            let mut errors = FormErrors::default();
            errors.push("", "request.rejected");
            return Err(errors);
        }
        if let Some(name) = duplicate_json_key(body) {
            let mut errors = FormErrors::default();
            errors.push(name, "validation.duplicate");
            return Err(errors);
        }
        let parsed = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(body)
            .map_err(|_| {
                let mut errors = FormErrors::default();
                errors.push("", "validation.invalid_type");
                errors
            })?;
        let mut values = Self::default();
        for (name, value) in parsed {
            if !valid_field_name(&name) {
                let mut errors = FormErrors::default();
                errors.push(&name, "validation.invalid_type");
                return Err(errors);
            }
            if let serde_json::Value::Array(items) = value {
                if !multiple.contains(&name.as_str()) {
                    let mut errors = FormErrors::default();
                    errors.push(name, "validation.invalid_type");
                    return Err(errors);
                }
                for item in items {
                    let text = match json_scalar(&item) {
                        Some(text) => text,
                        None => {
                            let mut errors = FormErrors::default();
                            errors.push(name, "validation.invalid_type");
                            return Err(errors);
                        }
                    };
                    values.push_repeat(name.clone(), text);
                }
                continue;
            }
            let Some(text) = json_scalar(&value) else {
                let mut errors = FormErrors::default();
                errors.push(name, "validation.invalid_type");
                return Err(errors);
            };
            values.insert(name, text);
        }
        Ok(values)
    }
}

fn json_scalar(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(if *flag {
            "true".to_owned()
        } else {
            "false".to_owned()
        }),
        serde_json::Value::Null => Some(String::new()),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => None,
    }
}

pub fn reject_unknown(values: &FormValues, allowed: &[&str]) -> Result<(), FormErrors> {
    let mut errors = FormErrors::default();
    for name in values.names() {
        if name != "csrf_token" && !allowed.contains(&name) {
            errors.push(name, "validation.unknown_field");
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TextSpec {
    pub name: &'static str,
    pub required: bool,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub email: bool,
    pub url: bool,
}

pub fn required_text(values: &FormValues, spec: TextSpec) -> Result<String, FieldFailure> {
    let value = values.get(spec.name).unwrap_or("").trim();
    match text_code(
        value,
        spec.required,
        spec.min_length,
        spec.max_length,
        spec.email,
        spec.url,
    ) {
        Some(code) => Err(FieldFailure {
            field: spec.name.to_owned(),
            code,
        }),
        None => Ok(value.to_owned()),
    }
}

pub fn optional_text(values: &FormValues, spec: TextSpec) -> Result<Option<String>, FieldFailure> {
    let value = values.get(spec.name).unwrap_or("").trim();
    if value.is_empty() {
        return Ok(None);
    }
    let mut spec = spec;
    spec.required = true;
    required_text(values, spec).map(Some)
}

pub fn required_date(values: &FormValues, name: &'static str) -> Result<NaiveDate, FieldFailure> {
    temporal(values, name, parse_date)
}

pub fn optional_date(
    values: &FormValues,
    name: &'static str,
) -> Result<Option<NaiveDate>, FieldFailure> {
    optional_temporal(values, name, parse_date)
}

pub fn required_time(values: &FormValues, name: &'static str) -> Result<NaiveTime, FieldFailure> {
    temporal(values, name, parse_time)
}

pub fn optional_time(
    values: &FormValues,
    name: &'static str,
) -> Result<Option<NaiveTime>, FieldFailure> {
    optional_temporal(values, name, parse_time)
}

pub fn required_datetime_utc(
    values: &FormValues,
    name: &'static str,
) -> Result<DateTime<Utc>, FieldFailure> {
    temporal(values, name, parse_datetime_utc)
}

pub fn optional_datetime_utc(
    values: &FormValues,
    name: &'static str,
) -> Result<Option<DateTime<Utc>>, FieldFailure> {
    optional_temporal(values, name, parse_datetime_utc)
}

/// Offset-free `datetime-local`. The input is interpreted as UTC.
pub fn required_datetime_local(
    values: &FormValues,
    name: &'static str,
) -> Result<DateTime<Utc>, FieldFailure> {
    temporal(values, name, parse_datetime_local)
}

fn temporal<T>(
    values: &FormValues,
    name: &'static str,
    parse: fn(&str) -> Result<T, &'static str>,
) -> Result<T, FieldFailure> {
    let value = values.get(name).unwrap_or("");
    if value.is_empty() {
        return Err(FieldFailure {
            field: name.to_owned(),
            code: "validation.required",
        });
    }
    parse(value).map_err(|code| FieldFailure {
        field: name.to_owned(),
        code,
    })
}

fn optional_temporal<T>(
    values: &FormValues,
    name: &'static str,
    parse: fn(&str) -> Result<T, &'static str>,
) -> Result<Option<T>, FieldFailure> {
    let value = values.get(name).unwrap_or("");
    if value.is_empty() {
        return Ok(None);
    }
    parse(value).map(Some).map_err(|code| FieldFailure {
        field: name.to_owned(),
        code,
    })
}

pub fn required_i64(
    values: &FormValues,
    name: &'static str,
    min: Option<i64>,
    max: Option<i64>,
) -> Result<i64, FieldFailure> {
    match parse_i64(values.get(name).unwrap_or("").trim(), min, max) {
        Ok(value) => Ok(value),
        Err(code) => Err(FieldFailure {
            field: name.to_owned(),
            code,
        }),
    }
}

pub fn optional_i64(
    values: &FormValues,
    name: &'static str,
    min: Option<i64>,
    max: Option<i64>,
) -> Result<Option<i64>, FieldFailure> {
    let raw = values.get(name).unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(None);
    }
    required_i64(values, name, min, max).map(Some)
}

pub fn required_column_choice<'a>(
    values: &FormValues,
    column: &'a fexu_core::ColumnSpec,
) -> Result<&'a str, FieldFailure> {
    let text = values.get(column.name).unwrap_or("").trim();
    if let Some(choice) = column.choices.iter().find(|choice| choice.value == text) {
        Ok(choice.value)
    } else {
        Err(FieldFailure {
            field: column.name.to_owned(),
            code: "validation.choice",
        })
    }
}

pub fn choice_options(
    column: &fexu_core::ColumnSpec,
    locale: &str,
) -> Vec<(&'static str, &'static str)> {
    column
        .choices
        .iter()
        .map(|choice| {
            (
                choice.value,
                if locale == "de" {
                    choice.label_de
                } else {
                    choice.label_en
                },
            )
        })
        .collect()
}

pub fn render_choice_select(
    column: &fexu_core::ColumnSpec,
    locale: &str,
    selected: &str,
    required: bool,
) -> String {
    let mut html = format!(
        "<select id=\"{name}\" name=\"{name}\"{required}>",
        name = escape(column.name),
        required = if required { " required" } else { "" }
    );
    for (value, label) in choice_options(column, locale) {
        let mark = if value == selected { " selected" } else { "" };
        html.push_str(&format!(
            "<option value=\"{value}\"{mark}>{label}</option>",
            value = escape(value),
            label = escape(label),
        ));
    }
    html.push_str("</select>");
    html
}

pub fn required_decimal(
    values: &FormValues,
    name: &'static str,
    precision: u8,
    scale: u8,
) -> Result<fexu_core::Decimal, FieldFailure> {
    let text = values.get(name).unwrap_or("").trim();
    fexu_core::parse_decimal(text, precision, scale).map_err(|_| FieldFailure {
        field: name.to_owned(),
        code: "validation.decimal",
    })
}

pub fn required_bool(values: &FormValues, name: &'static str) -> Result<bool, FieldFailure> {
    match parse_bool(values.get(name).unwrap_or("").trim()) {
        Ok(value) => Ok(value),
        Err(code) => Err(FieldFailure {
            field: name.to_owned(),
            code,
        }),
    }
}

pub fn optional_bool(
    values: &FormValues,
    name: &'static str,
) -> Result<Option<bool>, FieldFailure> {
    let raw = values.get(name).unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(None);
    }
    required_bool(values, name).map(Some)
}

pub fn required_uuid(values: &FormValues, name: &'static str) -> Result<uuid::Uuid, FieldFailure> {
    match parse_uuid(values.get(name).unwrap_or("").trim()) {
        Ok(value) => Ok(value),
        Err(code) => Err(FieldFailure {
            field: name.to_owned(),
            code,
        }),
    }
}

pub fn optional_uuid(
    values: &FormValues,
    name: &'static str,
) -> Result<Option<uuid::Uuid>, FieldFailure> {
    let raw = values.get(name).unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(None);
    }
    required_uuid(values, name).map(Some)
}

pub fn required_choice<'a>(
    values: &'a FormValues,
    name: &'static str,
    options: &[&str],
) -> Result<&'a str, FieldFailure> {
    let value = values.get(name).unwrap_or("").trim();
    if value.is_empty() {
        return Err(FieldFailure {
            field: name.to_owned(),
            code: "validation.required",
        });
    }
    if options.contains(&value) {
        Ok(value)
    } else {
        Err(FieldFailure {
            field: name.to_owned(),
            code: "validation.choice",
        })
    }
}

pub fn optional_choice<'a>(
    values: &'a FormValues,
    name: &'static str,
    options: &[&str],
) -> Result<Option<&'a str>, FieldFailure> {
    let value = values.get(name).unwrap_or("").trim();
    if value.is_empty() {
        return Ok(None);
    }
    required_choice(values, name, options).map(Some)
}

/// Five digits. Shorter or longer values retain length-specific error codes.
pub fn required_postal(values: &FormValues, name: &'static str) -> Result<String, FieldFailure> {
    let value = required_text(
        values,
        TextSpec {
            name,
            required: true,
            min_length: Some(5),
            max_length: Some(5),
            email: false,
            url: false,
        },
    )?;
    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(value)
    } else {
        Err(FieldFailure {
            field: name.to_owned(),
            code: "validation.postal",
        })
    }
}

/// Only the exact checkbox value `1` counts. Other values are invalid; absence is not confirmation.
pub fn require_confirmation(values: &FormValues) -> Result<(), FormErrors> {
    let mut errors = FormErrors::default();
    match values.get("confirm") {
        Some("1") => {}
        Some(_) => errors.push("confirm", "validation.invalid"),
        None => errors.push("confirm", "validation.required"),
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub trait FexuForm: Sized {
    fn from_form(values: &FormValues) -> Result<Self, FormErrors>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactForm {
    pub name: String,
    pub email: String,
    pub message: String,
    pub website: Option<String>,
    pub topic: Option<String>,
}

impl FexuForm for ContactForm {
    fn from_form(values: &FormValues) -> Result<Self, FormErrors> {
        let mut errors = FormErrors::default();
        if let Err(unknown) =
            reject_unknown(values, &["name", "email", "message", "website", "topic"])
        {
            errors.fields.extend(unknown.fields);
        }
        let name = required_text(
            values,
            TextSpec {
                name: "name",
                required: true,
                min_length: Some(3),
                max_length: Some(100),
                email: false,
                url: false,
            },
        );
        let email = required_text(
            values,
            TextSpec {
                name: "email",
                required: true,
                min_length: None,
                max_length: Some(254),
                email: true,
                url: false,
            },
        );
        let message = required_text(
            values,
            TextSpec {
                name: "message",
                required: true,
                min_length: None,
                max_length: Some(2000),
                email: false,
                url: false,
            },
        );
        let website = optional_text(
            values,
            TextSpec {
                name: "website",
                required: false,
                min_length: None,
                max_length: Some(2048),
                email: false,
                url: true,
            },
        );
        let name = take(name, &mut errors);
        let email = take(email, &mut errors);
        let message = take(message, &mut errors);
        let website = take(website, &mut errors).flatten();
        let topic = take(
            optional_choice(values, "topic", &["order", "product", "other"]),
            &mut errors,
        )
        .flatten()
        .map(str::to_owned);
        if let (Some(name), Some(email)) = (&name, &email) {
            let local = email.split('@').next().unwrap_or("");
            if name.eq_ignore_ascii_case(local) {
                errors.push("", "validation.mismatch");
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Self {
            name: name.unwrap(),
            email: email.unwrap(),
            message: message.unwrap(),
            website,
            topic,
        })
    }
}

fn take<T>(result: Result<T, FieldFailure>, errors: &mut FormErrors) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(failure) => {
            errors.fields.push(failure);
            None
        }
    }
}

pub fn message(locale: &str, code: &str) -> &'static str {
    fexu_core::message_text(locale, code)
}

pub use fexu_core::{localize_detail, message_for, FieldOverride};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(unpredictable_function_pointer_comparisons)]
pub enum Widget {
    Text,
    Email,
    Password,
    Number,
    Url,
    Checkbox,
    Textarea,
    Select,
    SelectMultiple,
    File,
    Relation,
    Decimal,
    Date,
    Time,
    DateTime,
    Radio,
    CheckboxGroup,
    Hidden,
    Readonly,
    /// Caller-supplied markup. Request text is escaped by [`crate::WidgetInput`].
    Custom(crate::WidgetRender),
}

/// Visible field. `required` is only a hint; validation remains server-side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub widget: Widget,
    pub required: bool,
    pub help: &'static str,
    pub placeholder: &'static str,
    pub options: &'static [(&'static str, &'static str)],
    /// Static choice list. When this is non-empty, a select renders these
    /// labels instead of [`Self::options`]. `de` uses `label_de`; every other
    /// locale uses `label_en`.
    pub choice_values: &'static [fexu_core::ChoiceValue],
    pub class_name: &'static str,
    /// The control is not successful. A posted value is `validation.readonly`.
    pub locked: bool,
    /// Renders `disabled` and uses the same server rejection as [`Self::locked`].
    pub disabled: bool,
}

impl Field {
    pub const fn new(
        name: &'static str,
        label: &'static str,
        widget: Widget,
        required: bool,
    ) -> Self {
        Self {
            name,
            label,
            widget,
            required,
            help: "",
            placeholder: "",
            options: &[],
            choice_values: &[],
            class_name: "",
            locked: false,
            disabled: false,
        }
    }

    pub const fn locked(mut self) -> Self {
        self.locked = true;
        self
    }

    pub const fn disabled(mut self) -> Self {
        self.locked = true;
        self.disabled = true;
        self
    }

    pub const fn css_class(mut self, class_name: &'static str) -> Self {
        self.class_name = class_name;
        self
    }

    pub const fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    pub const fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = placeholder;
        self
    }

    pub const fn options(mut self, options: &'static [(&'static str, &'static str)]) -> Self {
        self.options = options;
        self
    }
}

#[derive(Debug, Clone, Copy)]
pub struct InputSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub input_type: &'static str,
    pub required: bool,
}

pub fn render_form(
    action: &str,
    csrf: Option<&str>,
    values: &FormValues,
    errors: &FormErrors,
    fields: &[InputSpec],
    locale: &str,
) -> String {
    let owned: Vec<Field> = fields.iter().map(field_from_input).collect();
    render_fields(action, csrf, values, errors, &owned, locale)
}

pub fn render_fields(
    action: &str,
    csrf: Option<&str>,
    values: &FormValues,
    errors: &FormErrors,
    fields: &[Field],
    locale: &str,
) -> String {
    render_fields_with(action, csrf, values, errors, fields, locale, &[])
}

pub fn render_fields_with(
    action: &str,
    csrf: Option<&str>,
    values: &FormValues,
    errors: &FormErrors,
    fields: &[Field],
    locale: &str,
    overrides: &[FieldOverride],
) -> String {
    let mut spec = render::FormRender::new(action, values, errors, fields, locale);
    spec.csrf = csrf;
    spec.overrides = overrides;
    render::render_form(spec)
}

fn field_from_input(spec: &InputSpec) -> Field {
    let widget = match spec.input_type {
        "email" => Widget::Email,
        "password" => Widget::Password,
        "number" => Widget::Number,
        "checkbox" => Widget::Checkbox,
        "url" => Widget::Url,
        "textarea" => Widget::Textarea,
        _ => Widget::Text,
    };
    Field::new(spec.name, spec.label, widget, spec.required)
}

pub(crate) fn render_control(
    field: &Field,
    input_name: &str,
    values: &[String],
    errors: &FormErrors,
    locale: &str,
) -> String {
    let value = values.first().map(String::as_str).unwrap_or("");
    let name = escape(input_name);
    let described = described_by(input_name, field, errors);
    let invalid = if errors.for_field(field.name).is_some() {
        " aria-invalid=\"true\""
    } else {
        ""
    };
    let required = if field.required { " required" } else { "" };
    let placeholder = if field.placeholder.is_empty() {
        String::new()
    } else {
        format!(" placeholder=\"{}\"", escape(field.placeholder))
    };
    let class = class_attr(field.class_name);
    if field.locked {
        let flag = if field.disabled { " disabled" } else { "" };
        return format!(
            "<span id=\"{name}\"{class}{flag}{described}{invalid}>{value}</span>",
            value = escape(value)
        );
    }
    match field.widget {
        Widget::Textarea => format!(
            "<textarea id=\"{name}\" name=\"{name}\"{class}{required}{placeholder}{described}{invalid}>{value}</textarea>",
            value = escape(value)
        ),
        Widget::Select | Widget::Relation => select_control(
            field,
            SelectMarkup {
                name: &name,
                value,
                class: &class,
                required,
                described: &described,
                invalid,
                locale,
            },
        ),
        Widget::SelectMultiple => {
            select_multiple(&name, field, values, &class, required, &described, invalid)
        }
        Widget::Checkbox => {
            let checked = if matches!(value, "true" | "1" | "on") {
                " checked"
            } else {
                ""
            };
            format!(
                "<input id=\"{name}\" name=\"{name}\" type=\"checkbox\" value=\"on\"{class}{checked}{required}{described}{invalid}>"
            )
        }
        Widget::Password => format!(
            "<input id=\"{name}\" name=\"{name}\" type=\"password\" value=\"\"{class}{required}{placeholder}{described}{invalid}>"
        ),
        Widget::File => format!(
            "<input id=\"{name}\" name=\"{name}\" type=\"file\"{class}{required}{described}{invalid}>"
        ),
        Widget::Email | Widget::Number | Widget::Url | Widget::Text => {
            let kind = match field.widget {
                Widget::Email => "email",
                Widget::Number => "number",
                Widget::Url => "url",
                _ => "text",
            };
            format!(
                "<input id=\"{name}\" name=\"{name}\" type=\"{kind}\" value=\"{value}\"{class}{required}{placeholder}{described}{invalid}>",
                value = escape(value)
            )
        }
        Widget::Decimal
        | Widget::Date
        | Widget::Time
        | Widget::DateTime
        | Widget::Radio
        | Widget::CheckboxGroup
        | Widget::Hidden
        | Widget::Readonly
        | Widget::Custom(_) => {
            widgets::render_special(field, input_name, values, required, &described, invalid, &class)
        }
    }
}

fn class_attr(class_name: &str) -> String {
    if class_name.is_empty() {
        String::new()
    } else {
        format!(" class=\"{}\"", escape(class_name))
    }
}

struct SelectMarkup<'a> {
    name: &'a str,
    value: &'a str,
    class: &'a str,
    required: &'a str,
    described: &'a str,
    invalid: &'a str,
    locale: &'a str,
}

fn select_control(field: &Field, markup: SelectMarkup<'_>) -> String {
    let SelectMarkup {
        name,
        value,
        class,
        required,
        described,
        invalid,
        locale,
    } = markup;
    let relation = if field.widget == Widget::Relation {
        " data-fexu-relation=\"true\""
    } else {
        ""
    };
    let mut html = format!(
        "<select id=\"{name}\" name=\"{name}\"{class}{required}{described}{invalid}{relation}>"
    );
    if !field.required {
        html.push_str("<option value=\"\"></option>");
    }
    if field.choice_values.is_empty() {
        for (option, label) in field.options {
            let selected = if *option == value { " selected" } else { "" };
            html.push_str(&format!(
                "<option value=\"{option}\"{selected}>{label}</option>",
                option = escape(option),
                label = escape(label)
            ));
        }
    } else {
        for choice in field.choice_values {
            let label = if locale == "de" {
                choice.label_de
            } else {
                choice.label_en
            };
            let selected = if choice.value == value {
                " selected"
            } else {
                ""
            };
            html.push_str(&format!(
                "<option value=\"{option}\"{selected}>{label}</option>",
                option = escape(choice.value),
                label = escape(label)
            ));
        }
    }
    html.push_str("</select>");
    html
}

fn select_multiple(
    name: &str,
    field: &Field,
    values: &[String],
    class: &str,
    required: &str,
    described: &str,
    invalid: &str,
) -> String {
    let mut html = format!(
        "<select id=\"{name}\" name=\"{name}\"{class} multiple{required}{described}{invalid}>"
    );
    for (option, label) in field.options {
        let selected = if values.iter().any(|value| value == option) {
            " selected"
        } else {
            ""
        };
        html.push_str(&format!(
            "<option value=\"{option}\"{selected}>{label}</option>",
            option = escape(option),
            label = escape(label)
        ));
    }
    html.push_str("</select>");
    html
}

fn described_by(id: &str, field: &Field, errors: &FormErrors) -> String {
    let mut ids = Vec::new();
    if errors.for_field(field.name).is_some() {
        ids.push(format!("{id}-error"));
    }
    if !field.help.is_empty() {
        ids.push(format!("{id}-help"));
    }
    if ids.is_empty() {
        String::new()
    } else {
        format!(" aria-describedby=\"{}\"", escape(&ids.join(" ")))
    }
}

pub fn render_page(title: &str, body: &str) -> String {
    render_page_in("de", title, body)
}

/// Render a standalone form page with a supported HTML language.
pub fn render_page_in(locale: &str, title: &str, body: &str) -> String {
    let lang = if locale == "de" { "de" } else { "en" };
    format!(
        "<!DOCTYPE html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><title>{}</title><link rel=\"stylesheet\" href=\"/static/css/app.css\"></head><body><main>{}</main></body></html>",
        escape(title),
        body
    )
}

pub fn contact_fields(locale: &str) -> [InputSpec; 4] {
    if locale == "de" {
        [
            InputSpec {
                name: "name",
                label: "Name",
                input_type: "text",
                required: true,
            },
            InputSpec {
                name: "email",
                label: "E-Mail",
                input_type: "email",
                required: true,
            },
            InputSpec {
                name: "message",
                label: "Nachricht",
                input_type: "text",
                required: true,
            },
            InputSpec {
                name: "website",
                label: "Website",
                input_type: "url",
                required: false,
            },
        ]
    } else {
        [
            InputSpec {
                name: "name",
                label: "Name",
                input_type: "text",
                required: true,
            },
            InputSpec {
                name: "email",
                label: "Email",
                input_type: "email",
                required: true,
            },
            InputSpec {
                name: "message",
                label: "Message",
                input_type: "text",
                required: true,
            },
            InputSpec {
                name: "website",
                label: "Website",
                input_type: "url",
                required: false,
            },
        ]
    }
}

const TOPICS: &[(&str, &str)] = &[
    ("order", "Bestellung"),
    ("product", "Produkt"),
    ("other", "Sonstiges"),
];

const TOPICS_EN: &[(&str, &str)] = &[
    ("order", "Order"),
    ("product", "Product"),
    ("other", "Other"),
];

pub fn contact_widgets(locale: &str) -> [Field; 5] {
    let german = locale == "de";
    let topics = if german { TOPICS } else { TOPICS_EN };
    [
        Field::new("name", "Name", Widget::Text, true).placeholder("Ada"),
        Field::new(
            "email",
            if german { "E-Mail" } else { "Email" },
            Widget::Email,
            true,
        ),
        Field::new(
            "topic",
            if german { "Thema" } else { "Topic" },
            Widget::Select,
            false,
        )
        .options(topics),
        Field::new(
            "message",
            if german { "Nachricht" } else { "Message" },
            Widget::Textarea,
            true,
        )
        .help(if german {
            "Höchstens 2000 Zeichen."
        } else {
            "At most 2000 characters."
        }),
        Field::new("website", "Website", Widget::Url, false),
    ]
}

/// `Create` and `Replace` require all mandatory fields; `Patch` preserves omitted fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitMode {
    Create,
    Replace,
    Patch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelField {
    pub name: &'static str,
    pub kind: ColumnKind,
    pub required: bool,
    pub precision: u8,
    pub scale: u8,
    pub choices: &'static [fexu_core::ChoiceValue],
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub format: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormSetupError {
    pub code: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoundValue {
    Unchanged,
    Null,
    Text(String),
    Integer(i64),
    Boolean(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundField {
    pub name: &'static str,
    pub value: BoundValue,
}

/// Only allowlisted names become fields. Primary keys and sensitive, read-only, or hidden admin fields are rejected.
pub fn model_fields(
    columns: &[ColumnSpec],
    admin: &[AdminFieldMeta],
    allow: &[&str],
) -> Result<Vec<ModelField>, FormSetupError> {
    let mut fields = Vec::new();
    for name in allow {
        if fields.iter().any(|field: &ModelField| field.name == *name) {
            return Err(FormSetupError {
                code: "form.duplicate_column",
            });
        }
        let Some(column) = columns.iter().find(|column| column.name == *name) else {
            return Err(FormSetupError {
                code: "form.unknown_column",
            });
        };
        if column.primary_key {
            return Err(FormSetupError {
                code: "form.protected_column",
            });
        }
        if admin
            .iter()
            .any(|meta| meta.name == *name && (meta.sensitive || meta.readonly || meta.hidden))
        {
            return Err(FormSetupError {
                code: "form.protected_column",
            });
        }
        fields.push(ModelField {
            name: column.name,
            kind: column.kind,
            required: !column.nullable && column.default_bool.is_none(),
            precision: column.precision,
            scale: column.scale,
            choices: column.choices,
            min: None,
            max: None,
            min_length: None,
            max_length: None,
            format: None,
        });
    }
    Ok(fields)
}

/// Copies `#[field(min, max)]` onto the allowlisted fields. Browser attributes are not consulted.
pub fn apply_bounds(fields: &mut [ModelField], bounds: &[fexu_core::NumericBound]) {
    for field in fields {
        if let Some(bound) = bounds.iter().find(|bound| bound.column == field.name) {
            field.min = bound.min;
            field.max = bound.max;
        }
    }
}

/// Checks posted admin or API values with the model contract.
///
/// Only keys that are present are checked. An omitted checkbox stays with the
/// repository. Control names such as `csrf_token` are ignored. Date, time,
/// datetime and JSON stay on their existing parsers. An empty contract does nothing.
pub fn bind_posted_contracts(
    creating: bool,
    columns: &[ColumnSpec],
    contracts: &[fexu_core::FieldContract],
    bounds: &[fexu_core::NumericBound],
    posted: &FormValues,
) -> Result<(), FormErrors> {
    if contracts.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = contracts
        .iter()
        .filter(|contract| {
            if creating {
                contract.in_create
            } else {
                contract.in_update
            }
        })
        .filter(|contract| posted.get(contract.column).is_some())
        .filter_map(|contract| {
            let column = columns
                .iter()
                .find(|column| column.name == contract.column)?;
            if column.primary_key
                || matches!(
                    column.kind,
                    ColumnKind::Date | ColumnKind::Time | ColumnKind::DateTime | ColumnKind::Json
                )
            {
                return None;
            }
            Some(contract.column)
        })
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let mut fields = match model_fields(columns, &[], &names) {
        Ok(fields) => fields,
        Err(error) => {
            let mut errors = FormErrors::default();
            errors.push_form(error.code);
            return Err(errors);
        }
    };
    apply_bounds(&mut fields, bounds);
    apply_contracts(&mut fields, contracts);
    let mut values = FormValues::default();
    for field in &fields {
        if let Some(value) = posted.get(field.name) {
            values.insert(field.name, value);
        }
    }
    bind_submission(SubmitMode::Create, &fields, &values, &[], &[]).map(|_| ())
}

/// Copies text limits and `format` from the same model contract used by JSON writes.
pub fn apply_contracts(fields: &mut [ModelField], contracts: &[fexu_core::FieldContract]) {
    for field in fields {
        if let Some(contract) = contracts.iter().find(|item| item.column == field.name) {
            field.min_length = contract.min_length.map(|value| value as usize);
            field.max_length = contract.max_length.map(|value| value as usize);
            field.format = contract.format;
        }
    }
}

pub fn model_widget(field: &ModelField, label: &'static str) -> Field {
    let widget = if field.format == Some("email") {
        Widget::Email
    } else if field.format == Some("url") {
        Widget::Url
    } else {
        match field.kind {
            ColumnKind::BigInt => Widget::Number,
            ColumnKind::Boolean => Widget::Checkbox,
            ColumnKind::Date => Widget::Date,
            ColumnKind::Time => Widget::Time,
            ColumnKind::Decimal => Widget::Decimal,
            ColumnKind::Choice if !field.choices.is_empty() => Widget::Select,
            ColumnKind::Text
            | ColumnKind::Uuid
            | ColumnKind::DateTime
            | ColumnKind::Choice
            | ColumnKind::Json => Widget::Text,
        }
    };
    let mut built = Field::new(field.name, label, widget, field.required);
    if field.kind == ColumnKind::Choice {
        built.choice_values = field.choices;
    }
    built
}

/// `choices` restricts field values to allowed options. Extra input fields are rejected.
pub fn bind_model(
    mode: SubmitMode,
    fields: &[ModelField],
    values: &FormValues,
    choices: &[(&str, &[&str])],
) -> Result<Vec<BoundField>, FormErrors> {
    let mut errors = FormErrors::default();
    for name in values.names() {
        if name != "csrf_token" && !fields.iter().any(|field| field.name == name) {
            errors.push(name, "validation.unknown_field");
        }
    }
    let mut bound = Vec::new();
    for field in fields {
        match bind_one(mode, field, values, choices) {
            Ok(value) => bound.push(BoundField {
                name: field.name,
                value,
            }),
            Err(code) => errors.push(field.name, code),
        }
    }
    if errors.is_empty() {
        Ok(bound)
    } else {
        Err(errors)
    }
}

/// HTML and JSON use the same binding. Protected field names are never accepted.
pub fn bind_submission(
    mode: SubmitMode,
    fields: &[ModelField],
    values: &FormValues,
    choices: &[(&str, &[&str])],
    protected: &[&str],
) -> Result<Vec<BoundField>, FormErrors> {
    let mut errors = FormErrors::default();
    let mut filtered = values.clone();
    for name in protected {
        if filtered.get(name).is_some() {
            errors.push(*name, "validation.readonly");
            filtered.remove(name);
        }
    }
    match bind_model(mode, fields, &filtered, choices) {
        Ok(bound) if errors.is_empty() => Ok(bound),
        Ok(_) => Err(errors),
        Err(mut more) => {
            errors.fields.append(&mut more.fields);
            Err(errors)
        }
    }
}

/// Selection whose options the caller has already restricted with `QueryScope`.
pub fn render_relation_select(
    name: &str,
    label: &str,
    options: &[(&str, &str)],
    current: &str,
    required: bool,
) -> String {
    let mut html = format!("<label for=\"{}\">{}</label>", escape(name), escape(label));
    html.push_str(&select_markup(name, options, current, required));
    html
}

fn select_markup(name: &str, options: &[(&str, &str)], current: &str, required: bool) -> String {
    let required = if required { " required" } else { "" };
    let mut html = format!(
        "<select id=\"{name}\" name=\"{name}\"{required} data-fexu-relation=\"true\">",
        name = escape(name)
    );
    if required.is_empty() {
        html.push_str("<option value=\"\"></option>");
    }
    for (option, label) in options {
        let selected = if *option == current { " selected" } else { "" };
        html.push_str(&format!(
            "<option value=\"{option}\"{selected}>{label}</option>",
            option = escape(option),
            label = escape(label)
        ));
    }
    html.push_str("</select>");
    html
}

fn bind_one(
    mode: SubmitMode,
    field: &ModelField,
    values: &FormValues,
    choices: &[(&str, &[&str])],
) -> Result<BoundValue, &'static str> {
    let Some(raw) = values.get(field.name) else {
        if mode == SubmitMode::Patch {
            return Ok(BoundValue::Unchanged);
        }
        return if field.required {
            Err("validation.required")
        } else {
            Ok(BoundValue::Null)
        };
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return if field.required {
            Err("validation.required")
        } else {
            Ok(BoundValue::Null)
        };
    }
    if let Some((_, options)) = choices.iter().find(|(name, _)| *name == field.name) {
        if !options.contains(&raw) {
            return Err("validation.choice");
        }
    }
    match field.kind {
        ColumnKind::BigInt => parse_i64(raw, field.min, field.max).map(BoundValue::Integer),
        ColumnKind::Boolean => parse_bool(raw).map(BoundValue::Boolean),
        ColumnKind::Uuid => parse_uuid(raw).map(|id| BoundValue::Text(id.to_string())),
        ColumnKind::Date => parse_date(raw).map(|_| BoundValue::Text(raw.to_owned())),
        ColumnKind::Time => parse_time(raw).map(|_| BoundValue::Text(raw.to_owned())),
        ColumnKind::DateTime => parse_datetime_utc(raw).map(|_| BoundValue::Text(raw.to_owned())),
        ColumnKind::Text => {
            let email = field.format == Some("email");
            let url = field.format == Some("url");
            if let Some(code) = text_code(raw, true, field.min_length, field.max_length, email, url)
            {
                return Err(code);
            }
            if field.format == Some("slug") {
                fexu_core::check_slug(field.name, raw).map_err(|_| "validation.slug")?;
            }
            Ok(BoundValue::Text(raw.to_owned()))
        }
        ColumnKind::Json => fexu_core::canonical_json_text(raw)
            .map(BoundValue::Text)
            .map_err(|_| "validation.json"),
        ColumnKind::Decimal => {
            let value = parse_decimal(raw, field.precision, field.scale)
                .map_err(|_| "validation.decimal")?;
            if field
                .min
                .is_some_and(|min| value < fexu_core::Decimal::from(min))
            {
                return Err("validation.min_value");
            }
            if field
                .max
                .is_some_and(|max| value > fexu_core::Decimal::from(max))
            {
                return Err("validation.max_value");
            }
            format_decimal(value, field.scale)
                .map(BoundValue::Text)
                .map_err(|_| "validation.decimal")
        }
        ColumnKind::Choice => {
            if field.choices.iter().any(|choice| choice.value == raw) {
                Ok(BoundValue::Text(raw.to_owned()))
            } else {
                Err("validation.choice")
            }
        }
    }
}

/// Hard cap for one formset. A larger `max_rows` is rejected.
pub const FORMSET_MAX_ROWS: usize = 100;

/// Binds `prefix_TOTAL_FORMS` rows. Field names are `prefix_0_name`.
///
/// `max_rows` is the application limit and must be between 1 and [`FORMSET_MAX_ROWS`].
/// Extra indexes and an oversized total are errors. Each row is parsed with `parse`,
/// and its errors keep the prefixed field name.
pub fn bind_formset<T>(
    values: &FormValues,
    prefix: &str,
    max_rows: usize,
    mode: SubmitMode,
    mut parse: impl FnMut(SubmitMode, &FormValues) -> Result<T, FormErrors>,
) -> Result<Vec<T>, FormErrors> {
    let mut errors = FormErrors::default();
    if !valid_field_name(prefix) || max_rows == 0 || max_rows > FORMSET_MAX_ROWS {
        errors.push(prefix, "form.formset");
        return Err(errors);
    }
    let total_name = format!("{prefix}_TOTAL_FORMS");
    let initial_name = format!("{prefix}_INITIAL_FORMS");
    let total = match values.get(&total_name).map(str::trim) {
        Some(raw) => match raw.parse::<usize>() {
            Ok(total) if total <= max_rows => total,
            Ok(_) => {
                errors.push(&total_name, "validation.formset_size");
                return Err(errors);
            }
            Err(_) => {
                errors.push(&total_name, "validation.invalid_type");
                return Err(errors);
            }
        },
        None => {
            errors.push(&total_name, "validation.required");
            return Err(errors);
        }
    };
    if let Some(raw) = values.get(&initial_name).map(str::trim) {
        match raw.parse::<usize>() {
            Ok(initial) if initial <= total => {}
            Ok(_) => errors.push(&initial_name, "validation.formset_size"),
            Err(_) => errors.push(&initial_name, "validation.invalid_type"),
        }
    }
    let marker = format!("{prefix}_");
    for name in values.names() {
        if name == total_name || name == initial_name || !name.starts_with(&marker) {
            continue;
        }
        let rest = &name[marker.len()..];
        let Some((index, _)) = rest.split_once('_') else {
            errors.push(name, "validation.unknown_field");
            continue;
        };
        match index.parse::<usize>() {
            Ok(index) if index < total => {}
            _ => errors.push(name, "validation.formset_size"),
        }
    }
    let mut rows = Vec::with_capacity(total);
    for index in 0..total {
        let row_prefix = format!("{prefix}_{index}_");
        let mut row = FormValues::default();
        for name in values.names() {
            if let Some(field) = name.strip_prefix(&row_prefix) {
                if let Some(value) = values.get(name) {
                    row.insert(field, value);
                }
            }
        }
        match parse(mode, &row) {
            Ok(item) => rows.push(item),
            Err(row_errors) => {
                for failure in row_errors.fields {
                    let field = if failure.field.is_empty() {
                        row_prefix.trim_end_matches('_').to_owned()
                    } else {
                        format!("{row_prefix}{}", failure.field)
                    };
                    errors.push(field, failure.code);
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(rows)
    } else {
        Err(errors)
    }
}

/// Stores an upload through the storage API.
///
/// The client name is never used as a path. Names containing a separator or
/// `..` are rejected. Size and content type are enforced by the storage root.
pub async fn store_upload(
    storage: &fexu_storage::LocalStorage,
    owner: uuid::Uuid,
    original_name: &str,
    bytes: &[u8],
) -> Result<fexu_storage::StoredFile, FormErrors> {
    let mut errors = FormErrors::default();
    if original_name.trim().is_empty()
        || original_name.contains("..")
        || original_name.contains('/')
        || original_name.contains('\\')
        || original_name.contains('\0')
    {
        errors.push("file", "validation.upload_name");
        return Err(errors);
    }
    match storage.save(owner, original_name, bytes).await {
        Ok(stored) => Ok(stored),
        Err(fexu_storage::StorageError::TooLarge) => {
            errors.push("file", "validation.upload_size");
            Err(errors)
        }
        Err(fexu_storage::StorageError::TypeRejected) => {
            errors.push("file", "validation.upload_type");
            Err(errors)
        }
        Err(_) => {
            errors.push("file", "validation.upload");
            Err(errors)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UploadPolicy {
    pub max_bytes: usize,
    pub kinds: &'static [&'static str],
}

/// Validates name, size, allowed type, and leading bytes for images.
pub fn inspect_upload(
    original_name: &str,
    content_type: &str,
    bytes: &[u8],
    policy: UploadPolicy,
) -> Result<(), FormErrors> {
    let mut errors = FormErrors::default();
    if original_name.trim().is_empty()
        || original_name.contains("..")
        || original_name.contains('/')
        || original_name.contains('\\')
        || original_name.contains('\0')
    {
        errors.push("file", "validation.upload_name");
        return Err(errors);
    }
    if bytes.len() > policy.max_bytes {
        errors.push("file", "validation.upload_size");
        return Err(errors);
    }
    if !policy.kinds.contains(&content_type) {
        errors.push("file", "validation.upload_type");
        return Err(errors);
    }
    if content_type.starts_with("image/") && !image_matches(content_type, bytes) {
        errors.push("file", "validation.upload_type");
        return Err(errors);
    }
    Ok(())
}

fn image_matches(content_type: &str, bytes: &[u8]) -> bool {
    match content_type {
        "image/png" => bytes.starts_with(&[0x89, b'P', b'N', b'G']),
        "image/jpeg" => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/gif" => bytes.starts_with(b"GIF8"),
        "image/webp" => bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormsetPlan {
    pub create: usize,
    pub update: usize,
    pub delete: usize,
}

/// Counts inserted, updated, and deleted rows. The database writes them in one transaction.
pub fn plan_formset(
    initial: usize,
    total: usize,
    delete_indexes: &[usize],
) -> Result<FormsetPlan, &'static str> {
    if total > FORMSET_MAX_ROWS || initial > total {
        return Err("validation.formset_size");
    }
    let mut seen = Vec::new();
    let mut deleted_existing = 0;
    let mut deleted_new = 0;
    for index in delete_indexes {
        if *index >= total || seen.contains(index) {
            return Err("validation.formset_size");
        }
        seen.push(*index);
        if *index < initial {
            deleted_existing += 1;
        } else {
            deleted_new += 1;
        }
    }
    Ok(FormsetPlan {
        update: initial - deleted_existing,
        create: total - initial - deleted_new,
        delete: deleted_existing,
    })
}

fn duplicate_json_key(body: &str) -> Option<String> {
    let bytes = body.as_bytes();
    let mut index = 0;
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    if index >= bytes.len() || bytes[index] != b'{' {
        return None;
    }
    index += 1;
    let mut seen = Vec::new();
    loop {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b'}' {
            return None;
        }
        if index >= bytes.len() || bytes[index] != b'"' {
            return None;
        }
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index] != b'"' {
            if bytes[index] == b'\\' {
                index += 1;
            }
            index += 1;
        }
        if index >= bytes.len() {
            return None;
        }
        let key = body[start..index].to_owned();
        if seen.iter().any(|existing: &String| existing == &key) {
            return Some(key);
        }
        seen.push(key);
        index += 1;
        while index < bytes.len() && bytes[index] != b',' && bytes[index] != b'}' {
            if bytes[index] == b'"' {
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    if bytes[index] == b'\\' {
                        index += 1;
                    }
                    index += 1;
                }
            }
            if index < bytes.len() {
                index += 1;
            }
        }
        if index < bytes.len() && bytes[index] == b',' {
            index += 1;
            continue;
        }
        return None;
    }
}

pub fn escape(value: &str) -> String {
    let mut output = String::new();
    for char in value.chars() {
        match char {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(char),
        }
    }
    output
}

pub(crate) fn valid_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || char == '_')
}

fn decode(value: &str) -> String {
    let mut output = Vec::new();
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = &value[index + 1..index + 3];
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    output.push(byte);
                    index += 3;
                } else {
                    output.push(b'%');
                    index += 1;
                }
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

mod contract;
mod formset;
mod relations;
mod render;
mod validate;
mod widgets;
pub use contract::{
    bind_create, bind_declared, bind_in_context, bind_update, posted_csrf, render_presentation,
    CleanField, CleanValue, DeclaredField, FieldAccess, FieldCheck, FormContext, InputKind,
    Presentation,
};
pub use formset::{
    bind_inline_formset, bind_model_formset, render_formset_management, InlineAction, InlineChange,
    InlineFormset, ModelFormset,
};
pub use relations::{
    bind_relation, relation_window, render_relation_widget, BoundRelation, RelationInput,
    RelationLink, RelationOption, RelationPresentation, RelationWidget, RELATION_PAGE_LIMIT,
};
pub use render::{
    order_fields, render_form as render_configured, unprefix, FieldFragments, FieldTemplate,
    FormFragments, FormRender, FormTemplate,
};
pub use validate::{
    constraint_errors, constraint_errors_from_message, validation_order, ConstraintKind,
};
pub use widgets::{WidgetInput, WidgetRender};

#[cfg(test)]
mod tests {
    use super::{
        apply_bounds, apply_contracts, bind_formset, bind_model, bind_posted_contracts,
        bind_submission, escape, inspect_upload, message, model_fields, model_widget, plan_formset,
        render_fields, render_relation_select, require_confirmation, required_choice, required_i64,
        required_postal, required_uuid, store_upload, BoundValue, ContactForm, FexuForm, Field,
        FormErrors, FormValues, ModelField, SubmitMode, UploadPolicy, Widget,
    };
    use fexu_core::{AdminFieldMeta, ColumnKind, ColumnSpec, NumericBound};
    use fexu_storage::Storage;

    #[test]
    fn confirmation_accepts_only_the_checkbox_value() {
        let mut missing = FormValues::default();
        missing.insert("email", "ada@example.com");
        assert_eq!(
            require_confirmation(&missing)
                .expect_err("fehlt")
                .for_field("confirm"),
            Some("validation.required")
        );
        let mut forged = FormValues::default();
        forged.insert("confirm", "true");
        assert_eq!(
            require_confirmation(&forged)
                .expect_err("falsch")
                .for_field("confirm"),
            Some("validation.invalid")
        );
        let mut accepted = FormValues::default();
        accepted.insert("confirm", "1");
        assert!(require_confirmation(&accepted).is_ok());
    }

    #[test]
    fn contact_form_collects_field_errors_and_escapes() {
        let mut values = FormValues::default();
        values.insert("name", "Al");
        values.insert("email", "keine");
        values.insert("message", "<script>");
        values.insert("extra", "1");
        let errors = ContactForm::from_form(&values).expect_err("ungültig");
        assert!(errors.for_field("name").is_some());
        assert_eq!(errors.for_field("email"), Some("validation.email"));
        assert_eq!(errors.for_field("extra"), Some("validation.unknown_field"));
        assert!(escape("<script>").contains("&lt;script&gt;"));
    }

    #[test]
    fn contact_form_rejects_matching_name_and_email() {
        let mut values = FormValues::default();
        values.insert("name", "ada");
        values.insert("email", "ada@example.com");
        values.insert("message", "Hallo");
        let errors = ContactForm::from_form(&values).expect_err("kreuzfeld");
        assert_eq!(errors.for_field(""), Some("validation.mismatch"));
    }

    #[test]
    fn numbers_and_uuids_are_typed() {
        let mut values = FormValues::default();
        values.insert("count", "12");
        values.insert("id", "00000000-0000-0000-0000-000000000001");
        assert_eq!(
            required_i64(&values, "count", Some(1), Some(20)).unwrap(),
            12
        );
        assert!(required_uuid(&values, "id").is_ok());
        values.insert("count", "3.5");
        assert_eq!(
            required_i64(&values, "count", None, None).unwrap_err().code,
            "validation.invalid_type"
        );
    }

    #[test]
    fn urlencoded_roundtrip_keeps_only_named_fields() {
        let values =
            FormValues::parse_urlencoded("name=Ada+Lovelace&email=ada%40example.com").unwrap();
        assert_eq!(values.get("name"), Some("Ada Lovelace"));
        assert_eq!(values.get("email"), Some("ada@example.com"));
    }

    #[test]
    fn widgets_escape_values_labels_and_reject_unknown_options() {
        let mut values = FormValues::default();
        values.insert("note", "<script>");
        values.insert("topic", "\"><img>");
        values.insert("secret", "hunter2");
        let mut errors = FormErrors::default();
        errors.push("note", "validation.required");
        let fields = [
            Field::new("note", "<b>Notiz</b>", Widget::Textarea, true)
                .help("Hilfe <i>")
                .placeholder("\"hier\""),
            Field::new("topic", "Thema", Widget::Select, true).options(&[("order", "<ok>")]),
            Field::new("secret", "Geheim", Widget::Password, true),
        ];
        let html = render_fields("/save", None, &values, &errors, &fields, "de");
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;b&gt;Notiz&lt;/b&gt;"));
        assert!(html.contains("Hilfe &lt;i&gt;"));
        assert!(html.contains("placeholder=\"&quot;hier&quot;\""));
        assert!(html.contains("aria-describedby=\"note-error note-help\""));
        assert!(html.contains("<option value=\"order\">&lt;ok&gt;</option>"));
        assert!(!html.contains("\"><img>"));
        assert!(html.contains("type=\"password\" value=\"\""));
        assert!(!html.contains("hunter2"));
        assert_eq!(
            required_choice(&values, "topic", &["order"])
                .unwrap_err()
                .code,
            "validation.choice"
        );
    }

    #[test]
    fn choice_widget_renders_known_options_as_a_select() {
        const CHOICES: &[fexu_core::ChoiceValue] = &[fexu_core::ChoiceValue {
            value: "open",
            label_de: "Offen",
            label_en: "Open",
        }];
        let field = ModelField {
            name: "status",
            kind: ColumnKind::Choice,
            required: true,
            precision: 0,
            scale: 0,
            choices: CHOICES,
            min: None,
            max: None,
            min_length: None,
            max_length: None,
            format: None,
        };
        let widget = model_widget(&field, "Status");
        assert_eq!(widget.widget, Widget::Select);
        let mut values = FormValues::default();
        values.insert("status", "open");
        let german = render_fields(
            "/save",
            None,
            &values,
            &FormErrors::default(),
            &[widget],
            "de",
        );
        assert!(german.contains("<select"), "{german}");
        assert!(german.contains("value=\"open\""), "{german}");
        assert!(german.contains(" selected"), "{german}");
        assert!(german.contains(">Offen</option>"), "{german}");
        let english = render_fields(
            "/save",
            None,
            &values,
            &FormErrors::default(),
            &[widget],
            "en",
        );
        assert!(english.contains(">Open</option>"), "{english}");
        let empty = ModelField {
            choices: &[],
            ..field
        };
        assert_eq!(model_widget(&empty, "Status").widget, Widget::Text);
    }

    #[test]
    fn prefilled_values_remain_after_a_failed_submit() {
        let mut values = FormValues::default();
        values.insert("title", "Entwurf");
        values.insert("topic", "order");
        let mut errors = FormErrors::default();
        errors.push("title", "validation.min_length");
        let fields = [
            Field::new("title", "Titel", Widget::Text, true),
            Field::new("topic", "Thema", Widget::Select, true).options(&[("order", "Bestellung")]),
        ];
        let html = render_fields("/save", None, &values, &errors, &fields, "en");
        assert!(html.contains("value=\"Entwurf\""));
        assert!(html.contains("value=\"order\" selected"));
        assert!(html.contains("The text is too short."));
    }

    #[test]
    fn model_binding_rejects_unlisted_and_protected_fields() {
        let columns = [
            column("id", ColumnKind::Uuid, false, true),
            column("title", ColumnKind::Text, false, false),
            column("stock", ColumnKind::BigInt, true, false),
            column("secret", ColumnKind::Text, true, false),
        ];
        let admin = [admin_field("secret", true, false, false)];
        assert_eq!(
            model_fields(&columns, &admin, &["id"]).unwrap_err().code,
            "form.protected_column"
        );
        assert_eq!(
            model_fields(&columns, &admin, &["secret"])
                .unwrap_err()
                .code,
            "form.protected_column"
        );
        assert_eq!(
            model_fields(&columns, &admin, &["role"]).unwrap_err().code,
            "form.unknown_column"
        );
        let fields = model_fields(&columns, &admin, &["title", "stock"]).unwrap();
        let mut posted = FormValues::default();
        posted.insert("title", "Stift");
        posted.insert("role", "admin");
        let errors = bind_model(SubmitMode::Create, &fields, &posted, &[]).unwrap_err();
        assert_eq!(errors.for_field("role"), Some("validation.unknown_field"));
        let mut clean = FormValues::default();
        clean.insert("title", "Stift");
        let bound = bind_model(SubmitMode::Create, &fields, &clean, &[]).unwrap();
        assert_eq!(bound[0].value, BoundValue::Text("Stift".to_owned()));
        assert_eq!(bound[1].value, BoundValue::Null);
        let patched = bind_model(SubmitMode::Patch, &fields, &FormValues::default(), &[]).unwrap();
        assert_eq!(patched[0].value, BoundValue::Unchanged);
        let mut missing = FormValues::default();
        missing.insert("stock", "2");
        assert_eq!(
            bind_model(SubmitMode::Replace, &fields, &missing, &[])
                .unwrap_err()
                .for_field("title"),
            Some("validation.required")
        );
        let mut invalid = FormValues::default();
        invalid.insert("title", "Stift");
        invalid.insert("stock", "nope");
        let mut json_values = FormValues::default();
        json_values.insert("body", " { \"b\": 1 } ");
        let json_fields = [ModelField {
            name: "body",
            kind: ColumnKind::Json,
            required: true,
            precision: 0,
            scale: 0,
            choices: &[],
            min: None,
            max: None,
            min_length: None,
            max_length: None,
            format: None,
        }];
        let json_bound = bind_model(SubmitMode::Create, &json_fields, &json_values, &[]).unwrap();
        assert_eq!(
            json_bound[0].value,
            BoundValue::Text("{\"b\":1}".to_owned())
        );
        let mut broken_json = FormValues::default();
        broken_json.insert("body", "{");
        assert_eq!(
            bind_model(SubmitMode::Create, &json_fields, &broken_json, &[])
                .unwrap_err()
                .for_field("body"),
            Some("validation.json")
        );
        let mut with_csrf = FormValues::default();
        with_csrf.insert("csrf_token", "session-bound-token");
        with_csrf.insert("body", " { \"b\": 1, \"a\": null } ");
        let csrf_bound = bind_model(SubmitMode::Create, &json_fields, &with_csrf, &[]).unwrap();
        assert_eq!(
            csrf_bound[0].value,
            BoundValue::Text("{\"a\":null,\"b\":1}".to_owned())
        );
        with_csrf.insert("extra", "nope");
        assert_eq!(
            bind_model(SubmitMode::Create, &json_fields, &with_csrf, &[])
                .unwrap_err()
                .for_field("extra"),
            Some("validation.unknown_field")
        );
        assert_eq!(
            bind_model(SubmitMode::Replace, &fields, &invalid, &[])
                .unwrap_err()
                .for_field("stock"),
            Some("validation.invalid_type")
        );
        let mut choice = FormValues::default();
        choice.insert("title", "nope");
        assert_eq!(
            bind_model(
                SubmitMode::Replace,
                &fields,
                &choice,
                &[("title", &["Stift"])]
            )
            .unwrap_err()
            .for_field("title"),
            Some("validation.choice")
        );
    }

    #[test]
    fn model_binding_checks_decimal_scale_and_choice_tokens() {
        let mut price = column("price", ColumnKind::Decimal, false, false);
        price.precision = 12;
        price.scale = 2;
        let mut status = column("status", ColumnKind::Choice, false, false);
        status.choices = &[fexu_core::ChoiceValue {
            value: "active",
            label_de: "Aktiv",
            label_en: "Active",
        }];
        let fields = model_fields(&[price, status], &[], &["price", "status"]).unwrap();
        let mut values = FormValues::default();
        values.insert("price", "0.10");
        values.insert("status", "active");
        let bound = bind_model(SubmitMode::Create, &fields, &values, &[]).unwrap();
        assert_eq!(bound[0].value, BoundValue::Text("0.10".to_owned()));
        assert_eq!(bound[1].value, BoundValue::Text("active".to_owned()));
        values.insert("price", "0.001");
        values.insert("status", "nope");
        let errors = bind_model(SubmitMode::Create, &fields, &values, &[]).unwrap_err();
        assert_eq!(errors.for_field("price"), Some("validation.decimal"));
        assert_eq!(errors.for_field("status"), Some("validation.choice"));
    }

    #[test]
    fn postal_code_uses_its_own_code() {
        let mut values = FormValues::default();
        values.insert("postal_code", "ABCDE");
        assert_eq!(
            required_postal(&values, "postal_code").unwrap_err().code,
            "validation.postal"
        );
        values.insert("postal_code", "10115");
        assert_eq!(required_postal(&values, "postal_code").unwrap(), "10115");
    }

    #[test]
    fn numeric_bounds_reject_browser_values_outside_the_model() {
        let stock = column("stock", ColumnKind::BigInt, false, false);
        let price = ColumnSpec {
            precision: 8,
            scale: 2,
            ..column("price", ColumnKind::Decimal, false, false)
        };
        let mut fields = model_fields(&[stock, price], &[], &["stock", "price"]).unwrap();
        apply_bounds(
            &mut fields,
            &[
                NumericBound {
                    column: "stock",
                    min: Some(0),
                    max: Some(10),
                },
                NumericBound {
                    column: "price",
                    min: Some(1),
                    max: None,
                },
            ],
        );
        let mut values = FormValues::default();
        values.insert("stock", "11");
        values.insert("price", "0.50");
        let errors = bind_model(SubmitMode::Create, &fields, &values, &[]).unwrap_err();
        assert_eq!(errors.for_field("stock"), Some("validation.max_value"));
        assert_eq!(errors.for_field("price"), Some("validation.min_value"));
        values.insert("stock", "4");
        values.insert("price", "1.25");
        let bound = bind_model(SubmitMode::Replace, &fields, &values, &[]).unwrap();
        assert_eq!(bound[0].value, BoundValue::Integer(4));
        assert_eq!(bound[1].value, BoundValue::Text("1.25".to_owned()));
        let patched = bind_model(SubmitMode::Patch, &fields, &FormValues::default(), &[]).unwrap();
        assert_eq!(patched[0].value, BoundValue::Unchanged);
    }

    #[test]
    fn formset_bounds_rows_and_prefixes_errors() {
        let mut values = FormValues::default();
        values.insert("lines_TOTAL_FORMS", "2");
        values.insert("lines_0_name", "one");
        values.insert("lines_1_name", "");
        values.insert("lines_2_name", "extra");
        let errors = bind_formset(&values, "lines", 5, SubmitMode::Create, |_mode, row| {
            let mut errors = FormErrors::default();
            match row.get("name").map(str::trim) {
                Some(name) if !name.is_empty() => Ok(name.to_owned()),
                _ => {
                    errors.push("name", "validation.required");
                    Err(errors)
                }
            }
        })
        .unwrap_err();
        assert_eq!(
            errors.for_field("lines_1_name"),
            Some("validation.required")
        );
        assert_eq!(
            errors.for_field("lines_2_name"),
            Some("validation.formset_size")
        );
        let mut values = FormValues::default();
        values.insert("lines_TOTAL_FORMS", "1");
        values.insert("lines_0_name", "one");
        let rows = bind_formset(&values, "lines", 5, SubmitMode::Create, |_mode, row| {
            Ok(row.get("name").unwrap_or("").to_owned())
        })
        .unwrap();
        assert_eq!(rows, vec!["one".to_owned()]);
        values.insert("lines_TOTAL_FORMS", "9");
        let oversized = bind_formset(&values, "lines", 2, SubmitMode::Create, |_mode, row| {
            Ok(row.get("name").unwrap_or("").to_owned())
        })
        .unwrap_err();
        assert_eq!(
            oversized.for_field("lines_TOTAL_FORMS"),
            Some("validation.formset_size")
        );
    }

    #[tokio::test]
    async fn upload_rejects_traversal_and_stores_a_png() {
        let root = std::env::temp_dir().join(format!("fexu-upload-{}", uuid::Uuid::new_v4()));
        let storage = fexu_storage::LocalStorage::open(&root, 32, &["image/png"]).unwrap();
        let owner = uuid::Uuid::from_u128(3);
        let traversed = store_upload(&storage, owner, "../secret.png", b"not-a-png")
            .await
            .unwrap_err();
        assert_eq!(traversed.for_field("file"), Some("validation.upload_name"));
        let png: &[u8] = b"\x89PNG\r\n\x1a\nsafe";
        let stored = store_upload(&storage, owner, "photo.png", png)
            .await
            .unwrap();
        assert_eq!(stored.original_name, "photo.png");
        assert!(!stored.id.to_string().contains(".."));
        let (_meta, bytes) = storage.read(owner, stored.id).await.unwrap();
        assert_eq!(bytes, png);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn url_contract_matches_across_html_and_json() {
        let mut fields = model_fields(
            &[column("site", ColumnKind::Text, true, false)],
            &[],
            &["site"],
        )
        .unwrap();
        apply_contracts(
            &mut fields,
            &[fexu_core::FieldContract {
                column: "site",
                in_create: true,
                in_update: true,
                create_required: false,
                min_length: None,
                max_length: Some(80),
                format: Some("url"),
                api_read: true,
            }],
        );
        assert_eq!(model_widget(&fields[0], "Site").widget, Widget::Url);
        let html = FormValues::parse_urlencoded("site=not-a-url").unwrap();
        let json = FormValues::parse_json(r#"{"site":"not-a-url"}"#).unwrap();
        assert_eq!(
            bind_model(SubmitMode::Create, &fields, &html, &[])
                .unwrap_err()
                .for_field("site"),
            Some("validation.url")
        );
        assert_eq!(
            bind_model(SubmitMode::Create, &fields, &json, &[])
                .unwrap_err()
                .for_field("site"),
            Some("validation.url")
        );
        let empty = FormValues::parse_urlencoded("site=").unwrap();
        assert_eq!(
            bind_model(SubmitMode::Create, &fields, &empty, &[]).unwrap()[0].value,
            BoundValue::Null
        );
        let accepted = FormValues::parse_json(r#"{"site":"https://example.com"}"#).unwrap();
        assert_eq!(
            bind_model(SubmitMode::Create, &fields, &accepted, &[]).unwrap()[0].value,
            BoundValue::Text("https://example.com".to_owned())
        );
        assert!(message("en", "validation.url").contains("http"));
        assert!(fexu_core::localize_detail("de", "field:site: validation.url").contains("http"));
    }

    #[test]
    fn posted_contracts_reject_present_values_and_ignore_controls() {
        let mut title = column("title", ColumnKind::Text, false, false);
        title.choices = &[];
        let stock = column("stock", ColumnKind::BigInt, false, false);
        let contracts = [
            fexu_core::FieldContract {
                column: "title",
                in_create: true,
                in_update: true,
                create_required: true,
                min_length: Some(2),
                max_length: Some(4),
                format: None,
                api_read: true,
            },
            fexu_core::FieldContract {
                column: "site",
                in_create: true,
                in_update: true,
                create_required: false,
                min_length: None,
                max_length: None,
                format: Some("url"),
                api_read: true,
            },
            fexu_core::FieldContract {
                column: "stock",
                in_create: true,
                in_update: true,
                create_required: true,
                min_length: None,
                max_length: None,
                format: None,
                api_read: true,
            },
        ];
        let bounds = [fexu_core::NumericBound {
            column: "stock",
            min: Some(1),
            max: Some(5),
        }];
        let columns = [
            title,
            column("site", ColumnKind::Text, true, false),
            stock,
            column("kept_on", ColumnKind::Date, false, false),
        ];
        let mut posted = FormValues::default();
        posted.insert("csrf_token", "token");
        posted.insert("owner_id", "forged");
        posted.insert("kept_on", "not-a-date");
        assert!(bind_posted_contracts(true, &columns, &contracts, &bounds, &posted).is_ok());
        posted.insert("title", "ää");
        posted.insert("site", "https://example.com");
        posted.insert("stock", "2");
        assert!(bind_posted_contracts(true, &columns, &contracts, &bounds, &posted).is_ok());
        posted.insert("title", "äääää");
        let too_long =
            bind_posted_contracts(true, &columns, &contracts, &bounds, &posted).unwrap_err();
        assert_eq!(too_long.for_field("title"), Some("validation.max_length"));
        posted.insert("title", "Ok");
        posted.insert("site", "not a url");
        posted.insert("stock", "9");
        let errors =
            bind_posted_contracts(true, &columns, &contracts, &bounds, &posted).unwrap_err();
        assert_eq!(errors.for_field("title"), None);
        assert_eq!(errors.for_field("site"), Some("validation.url"));
        assert_eq!(errors.for_field("stock"), Some("validation.max_value"));
        posted.insert("title", "");
        let required =
            bind_posted_contracts(true, &columns, &contracts, &bounds, &posted).unwrap_err();
        assert_eq!(required.for_field("title"), Some("validation.required"));
        assert!(bind_posted_contracts(true, &columns, &[], &[], &posted).is_ok());
    }

    fn column(
        name: &'static str,
        kind: ColumnKind,
        nullable: bool,
        primary_key: bool,
    ) -> ColumnSpec {
        ColumnSpec {
            name,
            kind,
            nullable,
            primary_key,
            default_bool: None,
            unique: false,
            indexed: false,
            foreign_table: None,
            foreign_column: None,
            on_delete: None,
            precision: 0,
            scale: 0,
            choices: &[],
        }
    }

    fn admin_field(
        name: &'static str,
        sensitive: bool,
        readonly: bool,
        hidden: bool,
    ) -> AdminFieldMeta {
        AdminFieldMeta {
            name,
            label: name,
            list_display: false,
            list_link: false,
            searchable: false,
            sortable: false,
            filterable: false,
            readonly,
            hidden,
            sensitive,
            fieldset: "",
        }
    }

    #[test]
    fn html_and_json_share_codes_and_reject_forged_readonly_fields() {
        let fields = model_fields(
            &[column("title", ColumnKind::Text, false, false)],
            &[],
            &["title"],
        )
        .unwrap();
        let contract = fexu_core::FieldContract {
            column: "title",
            in_create: true,
            in_update: true,
            create_required: true,
            min_length: Some(1),
            max_length: Some(1),
            format: None,
            api_read: true,
        };
        let mut editable = fields.clone();
        apply_contracts(&mut editable, &[contract]);
        let html = FormValues::parse_urlencoded("title=%C3%A4").unwrap();
        let json = FormValues::parse_json(r#"{"title":"ä"}"#).unwrap();
        let html_bound = bind_submission(SubmitMode::Create, &editable, &html, &[], &[]).unwrap();
        let json_bound = bind_submission(SubmitMode::Create, &editable, &json, &[], &[]).unwrap();
        assert_eq!(html_bound, json_bound);
        let long = FormValues::parse_json(r#"{"title":"ää"}"#).unwrap();
        let too_long = bind_submission(SubmitMode::Create, &editable, &long, &[], &[]).unwrap_err();
        assert_eq!(too_long.for_field("title"), Some("validation.max_length"));
        assert_eq!(
            message("de", too_long.for_field("title").unwrap()),
            message("de", "validation.max_length")
        );
        assert_ne!(
            message("de", "validation.readonly"),
            message("en", "validation.readonly")
        );
        let forged = FormValues::parse_urlencoded("title=A&owner=forged").unwrap();
        let rejected =
            bind_submission(SubmitMode::Create, &editable, &forged, &[], &["owner"]).unwrap_err();
        assert_eq!(rejected.for_field("owner"), Some("validation.readonly"));
        assert!(FormValues::parse_urlencoded("title=A&title=B").is_err());
        assert!(FormValues::parse_json(r#"{"title":"A","title":"B"}"#).is_err());
        let page = render_relation_select("owner", "Owner <b>", &[("1", "<Ada>")], "1", true);
        assert!(page.contains("data-fexu-relation"));
        assert!(page.contains("&lt;Ada&gt;"));
        assert!(!page.contains("<Ada>"));
        assert!(!page.contains("<b>"));
        let upload = inspect_upload(
            "../secret.png",
            "image/png",
            &[0x89, b'P', b'N', b'G'],
            UploadPolicy {
                max_bytes: 8,
                kinds: &["image/png"],
            },
        );
        assert_eq!(
            upload.unwrap_err().for_field("file"),
            Some("validation.upload_name")
        );
        let forged_image = inspect_upload(
            "picture.png",
            "image/png",
            b"not-a-png",
            UploadPolicy {
                max_bytes: 32,
                kinds: &["image/png"],
            },
        );
        assert_eq!(
            forged_image.unwrap_err().for_field("file"),
            Some("validation.upload_type")
        );
        let plan = plan_formset(1, 2, &[0]).unwrap();
        assert_eq!(plan.update, 0);
        assert_eq!(plan.create, 1);
        assert_eq!(plan.delete, 1);
        assert!(plan_formset(2, 1, &[]).is_err());
        let file = Field::new("upload", "Upload", Widget::File, false);
        let html = render_fields(
            "/save",
            None,
            &FormValues::default(),
            &FormErrors::default(),
            &[file],
            "en",
        );
        assert!(html.contains("multipart/form-data"));
        assert!(html.contains("type=\"file\""));
        assert!(!html.contains("value="));
    }
}
