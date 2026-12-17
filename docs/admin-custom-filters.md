# Custom admin filters

[Overview](admin-extension-api.md)

## Implemented

`AdminFilter::equals` and `AdminFilter::choice` attach a GET field `filter.{name}` to the model list. `AdminFilter::date_range` attaches `filter.{name}.from` and `filter.{name}.to` as inclusive dates (`YYYY-MM-DD`) on a `Date` or `DateTime` column. A datetime column uses UTC midnight, and the end date stays included through the next midnight. Either edge may be omitted. The date hierarchy stays separate. The name must not be a model field. The column is a `'static` name from the registry and must belong to the model. It must not be the primary key and must not be hidden or sensitive.

An empty value omits the filter. A choice value must correspond to one of the fixed options, otherwise the list is 422. An equals value is bound by the column type. It is not used as SQL text. Search, sorting, date hierarchy, page size and the query scope of the object rule remain additionally active.

```rust
const STATUS: &[fexu::admin::FilterOption] = &[
    fexu::admin::FilterOption::new("open", "Offen", "Open"),
    fexu::admin::FilterOption::new("processed", "Bearbeitet", "Processed"),
];

registry.filter(
    fexu::admin::AdminFilter::choice("orders", "order_status", "status", STATUS)
        .labels("Status", "Status"),
)?;
```

The selection does not need JavaScript. A maximum of 20 options are allowed. A date range uses two `type="date"` inputs and does not accept a full timestamp. Nested inlines and the browser acceptance pass are not part of this filter.

## Related records

The native HTML list can filter by whether a readable related child matches a
fixed model predicate. Register the parent and child in the same admin registry
and use the child's foreign key to the parent id. For example, on a journal list:

```rust
registry.filter(
    fexu::admin::AdminFilter::relation_exists(
        "journal_stories",
        "french_edition",
        "journal_translations",
        "story_id",
        || fexu::db::all_of([
            fexu::db::col("language").eq("fr"),
            fexu::db::col("state").eq("published"),
        ]),
    )
    .labels("Französische Fassung veröffentlicht", "Published French edition"),
)?;
```

The facet has **Present** and
**Missing** choices. Missing includes both parents with no child and parents
with only children that do not match the predicate. Use two facets if you
want to distinguish an absent row from a row not yet published.

The child must allow list access. The child's read scope applies independently
from the parent's scope; an unreadable child cannot make a row count as
present. Filters combine with search, pagination totals and date drill-down.
This first version applies to the native model list, not dashboard widgets,
JSON endpoints, or related-record pickers. No migrations or handwritten SQL
are required to configure it.
