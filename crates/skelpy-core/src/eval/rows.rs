//! The row of a list that answers to a key. A row answers to a key when it is the key, in a list of identities, or
//! carries it as its `id`. The places of the rows of a list the state keeps, which a write carries to the list it
//! makes so that the next lookup reads one row, are the runtime's (docs/foundation-roadmap.md, B6); this reads the
//! list, and finds the same row.

use crate::value::Value;

/// Whether a row answers to a key.
#[must_use]
pub fn same_row(row: &Value, key: &Value) -> bool {
    row == key || row.field("id").map_or(&Value::None, Value::reveal) == key
}

/// The place of the first row that answers to a key.
#[must_use]
pub fn row_at(rows: &[Value], key: &Value) -> Option<usize> {
    rows.iter().position(|row| same_row(row, key))
}

#[cfg(test)]
mod tests {
    use super::row_at;
    use crate::value::{Rec, Value};
    use std::sync::Arc;

    fn row(id: u8) -> Value {
        Value::Rec(Arc::new(Rec::sorted(vec![("id".into(), Value::Id([id; 16]))])))
    }

    #[test]
    fn a_row_answers_to_its_id_and_an_id_to_itself() {
        let rows = [row(1), row(2), row(2)];
        assert_eq!(row_at(&rows, &Value::Id([2; 16])), Some(1));
        assert_eq!(row_at(&rows, &Value::Id([3; 16])), None);
        assert_eq!(row_at(&[Value::Id([4; 16])], &Value::Id([4; 16])), Some(0));
        assert_eq!(row_at(&rows, &Value::None), None);
    }

    #[test]
    fn a_list_of_texts_and_a_list_of_numbers_do_not_share_a_key() {
        let rows: Vec<Value> = (0..50)
            .map(|n: i64| {
                let id = if n % 2 == 1 { Value::Int(n) } else { Value::text(n.to_string()) };
                Value::Rec(Arc::new(Rec::sorted(vec![("id".into(), id), ("n".into(), Value::Int(n))])))
            })
            .collect();
        assert_eq!(row_at(&rows, &Value::text("7")), None);
        assert_eq!(row_at(&rows, &Value::Int(7)), Some(7));
        assert_eq!(row_at(&rows, &Value::text("8")), Some(8));
        assert_eq!(row_at(&rows, &Value::Int(8)), None);
    }
}
