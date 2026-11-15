use crate::model::Mapset;
use std::{cmp::Ordering, collections::HashMap};
pub fn compare(
    a: &Mapset,
    b: &Mapset,
    column: usize,
    ascending: bool,
    sizes: &HashMap<u64, u64>,
) -> Ordering {
    let order = match column {
        0 => a.id.cmp(&b.id),
        1 => (a.artist.to_lowercase(), a.title.to_lowercase())
            .cmp(&(b.artist.to_lowercase(), b.title.to_lowercase())),
        3 => match (sizes.get(&a.id), sizes.get(&b.id)) {
            (Some(a), Some(b)) => a.cmp(b),
            (Some(_), None) => return Ordering::Less,
            (None, Some(_)) => return Ordering::Greater,
            (None, None) => a.id.cmp(&b.id),
        },
        _ => a.id.cmp(&b.id),
    };
    let order = if ascending { order } else { order.reverse() };
    order.then(a.id.cmp(&b.id))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_id_and_size_and_case_insensitive_names() {
        let a = Mapset {
            id: 2,
            artist: "z".into(),
            ..Default::default()
        };
        let b = Mapset {
            id: 10,
            artist: "A".into(),
            ..Default::default()
        };
        let sizes = HashMap::from([(2, 50), (10, 100)]);
        assert_eq!(compare(&a, &b, 0, true, &sizes), Ordering::Less);
        assert_eq!(compare(&a, &b, 1, true, &sizes), Ordering::Greater);
        assert_eq!(compare(&a, &b, 3, false, &sizes), Ordering::Greater);
        assert_eq!(
            compare(&a, &b, 3, false, &HashMap::from([(2, 50)])),
            Ordering::Less
        );
    }
}
