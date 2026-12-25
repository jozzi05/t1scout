//! Top-level `_id` rewrite: case-fold 24-hex lookup keys; UUID `$eq` becomes `Or[identifier, _id]`.
//!
//! Compare on the collection lookup-key column. UUID items stay as sent. Other strings match
//! as-is. The parser runs no SQL.

use t1scout_core::query::{CmpOp, Column, Filter, Value};

use crate::ids::{is_uuid, ns_id_lookup_key};

use super::find::V1Collection;

/// Rewrite a built top-level `_id` predicate. Nested `$and` / `$or` `_id` keys are left unchanged.
pub(crate) fn rewrite<C: Column>(filter: Filter<C>, collection: &V1Collection<C>) -> Filter<C> {
    match filter {
        Filter::Cmp { col, op, value } if col == collection.id_col => {
            rewrite_cmp(col, op, value, collection)
        }
        Filter::In {
            col,
            values,
            negated,
        } if col == collection.id_col => Filter::In {
            col,
            values: values.into_iter().map(fold_value).collect(),
            negated,
        },
        Filter::And(parts) => Filter::And(
            parts
                .into_iter()
                .map(|part| rewrite(part, collection))
                .collect(),
        ),
        other => other,
    }
}

fn rewrite_cmp<C: Column>(
    col: C,
    op: CmpOp,
    value: Value,
    collection: &V1Collection<C>,
) -> Filter<C> {
    let Value::Text(text) = value else {
        return Filter::Cmp { col, op, value };
    };
    if op == CmpOp::Eq
        && is_uuid(&text)
        && let Some(identifier) = collection.identifier_col
    {
        return Filter::Or(vec![
            Filter::Cmp {
                col: identifier,
                op: CmpOp::Eq,
                value: Value::Text(text.clone()),
            },
            Filter::Cmp {
                col,
                op: CmpOp::Eq,
                value: Value::Text(text),
            },
        ]);
    }
    Filter::Cmp {
        col,
        op,
        value: fold_text(text),
    }
}

fn fold_value(value: Value) -> Value {
    match value {
        Value::Text(text) => fold_text(text),
        other => other,
    }
}

fn fold_text(text: String) -> Value {
    Value::Text(ns_id_lookup_key(&text).into_owned())
}
