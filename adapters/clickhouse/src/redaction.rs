use findings::{Action, Findings};
use json::Value;
use json_redaction::{Change, Found, Inspected, Part, Replacement, Reporting, Step, UNNAMED};
use service::incoming::Refusal;
use service::{Service, TelemetrySink};

use crate::columns::Columns;
use crate::configuration::{Settings, TypedColumns};
use crate::insert::{refused, Insert};
use crate::proxy::SIGNAL;
use crate::rows;

pub fn inspect(service: &Service, app: &str, insert: &Insert, rows: Vec<Value>) -> Result<Inspected, Refusal> {
    let mut documents = rows;
    documents.push(insert.names_as_members());
    service
        .detection
        .inspect(|policy, detector| json_redaction::inspect(policy, detector, app, documents))
        .map_err(|error| Refusal::new(413, "too_large", format!("the rows can't be read: {}", error.reason())))
}

pub fn rows_of<'inspected>(insert: &Insert, inspected: &'inspected Inspected) -> &'inspected [Value] {
    &inspected.originals()[..insert.row_count]
}

fn change_for(settings: &Settings, insert: &Insert, columns: &Columns, found: &Found) -> Change {
    if columns.holds_text(&found.steps) {
        return Change::Replace;
    }
    typed_change(settings, insert, columns, found)
}

fn typed_change(settings: &Settings, insert: &Insert, columns: &Columns, found: &Found) -> Change {
    let is_kept = columns.known(&found.steps).is_some_and(|(column, _)| insert.names_of(column).iter().any(|name| settings.kept_columns.contains(name)));
    match settings.typed_columns {
        _ if is_kept => Change::Keep,
        TypedColumns::Null => Change::Null,
        TypedColumns::Refuse => Change::Replace,
    }
}

fn typed_refusal(inspected: &Inspected, row: usize, found: &Found, columns: &Columns) -> Refusal {
    let (column, data_type) = columns.known(&found.steps).unwrap_or(("", ""));
    let shown = if inspected.shows_name(column) { column } else { UNNAMED };
    let outer_type = data_type.split('(').next().unwrap_or("");
    refused(format!(
        "row {} has {} in column {shown}, whose type, {outer_type}, can't hold a label in its place, so nothing was inserted. If this column may hold it, \
         add it to QEDACT_CLICKHOUSE_KEEP_COLUMNS; to store null instead, set QEDACT_CLICKHOUSE_TYPED_COLUMNS=null. qedact setup-clickhouse suggests which date columns to keep",
        row + 1,
        found.hit.entity
    ))
}

fn refuse_names(insert: &Insert, inspected: &Inspected, columns: Option<&Columns>) -> Result<(), Refusal> {
    let of_the_statement = inspected.found.get(insert.row_count).and_then(|found| found.first());
    if let Some(found) = of_the_statement {
        return Err(refused(format!("a name, id or token of this INSERT looks like it holds {}, so nothing was inserted", found.hit.entity)));
    }
    for (row, found) in inspected.found.iter().enumerate() {
        for found in found.iter().filter(|found| found.part == Part::Name) {
            if !columns.is_some_and(|columns| columns.may_rename(&found.steps)) {
                return Err(refused(format!("row {} has a column whose name looks like it holds {}, so nothing was inserted", row + 1, found.hit.entity)));
            }
        }
    }
    Ok(())
}

pub struct Outgoing {
    pub body: String,
    pub is_changed: bool,
    pub actions: Vec<Vec<Action>>,
}

pub fn unchanged(insert: &Insert, inspected: &Inspected) -> Outgoing {
    let actions = inspected.found.iter().map(|found| vec![Action::Flagged; found.len()]).collect();
    Outgoing { body: rows::written(rows_of(insert, inspected)), is_changed: false, actions }
}

pub fn redact(settings: &Settings, insert: &Insert, inspected: &Inspected, columns: Option<&Columns>) -> Result<Outgoing, Refusal> {
    refuse_names(insert, inspected, columns)?;
    let Some(columns) = columns else { return Ok(unchanged(insert, inspected)) };
    let mut actions = Vec::with_capacity(inspected.found.len());
    for (row, found) in inspected.found.iter().enumerate() {
        let mut row_actions = Vec::with_capacity(found.len());
        for found in found {
            let is_typed_value = found.part == Part::Value && !columns.holds_text(&found.steps);
            let change = if is_typed_value { typed_change(settings, insert, columns, found) } else { Change::Replace };
            if is_typed_value && change == Change::Replace {
                return Err(typed_refusal(inspected, row, found, columns));
            }
            row_actions.push(if change == Change::Keep { Action::Flagged } else { Action::Redacted });
        }
        actions.push(row_actions);
    }
    let mut redacted: Vec<Value> = inspected.redacted(Replacement::Labels, &|_, found| change_for(settings, insert, columns, found));
    redacted.truncate(insert.row_count);
    let is_changed = actions.iter().flatten().any(|action| *action == Action::Redacted);
    Ok(Outgoing { body: rows::written(&redacted), is_changed, actions })
}

pub fn report(service: &Service, sink: &dyn TelemetrySink, app: &str, insert: &Insert, inspected: &Inspected, action_of: &dyn Fn(usize, usize) -> Action) {
    let table = &insert.statement.table;
    let prefix = if inspected.shows_name(table) { format!("{table}.") } else { format!("{UNNAMED}.") };
    let reporting = Reporting { signal: SIGNAL, app, instance: &service.instance, field_prefix: &prefix };
    let mut findings = Findings::new();
    for (row, found) in inspected.found.iter().enumerate() {
        for (position, found) in found.iter().enumerate() {
            reporting.add(&mut findings, found, action_of(row, position));
        }
    }
    service.record_detection(SIGNAL, &findings, &inspected.stats);
    service.report(&findings, sink);
}

pub fn needs_columns(inspected: &Inspected) -> bool {
    let is_nested_or_value = |found: &Found| found.part == Part::Value || matches!(found.steps.as_slice(), [Step::Member(_), _, ..]);
    inspected.found.iter().flatten().any(is_nested_or_value)
}
