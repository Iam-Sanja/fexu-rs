# Custom admin widgets

[Overview](admin-extension-api.md)

## Implemented

`AdminWidget` changes the HTML representation of a visible field. It does not change `AdminFieldMeta`. Hidden, sensitive, primary and foreign keys are rejected by `seal`. A field has at most one widget. In unreleased development source toward v0.3.0, widget registration and sealing report configuration errors in English regardless of the browser locale. Check the error code (`extension.widget` for invalid configuration or `extension.duplicate` for a duplicate widget) rather than matching the message text. This does not change validation for submitted form values.

| Kind | HTML | Additional POST validation |
|---|---|---|
| `text` | `input type="text"` | Model validation rules |
| `textarea` |`textarea`, 1 to 4000 characters and 2 to 24 visible rows|Character limit of the widget and the model rules|
| `email` | `input type="email"` | `fexu_core::is_email` |
| `url` | `input type="url"` | `fexu_core::is_http_url` |
| `number` | `input type="number"` |Lower and upper limits, then the model rules|
| `readonly` | Text rather than an input | A submitted value is rejected with `field is not writable` |

```rust
registry
    .widget(fexu::admin::AdminWidget::textarea("orders", "customer", 120))?
    .widget(fexu::admin::AdminWidget::email("people", "email"))?
    .widget(fexu::admin::AdminWidget::number("products", "price_cents", Some(0), Some(1_000_000)))?
    .widget(fexu::admin::AdminWidget::readonly("orders", "status"))?;
```

Tera escapes the value. Validation errors keep the form open and do not write data. Drafts, CSRF and the three save destinations behave as in standard forms. Boolean and foreign-key fields retain their built-in controls.
