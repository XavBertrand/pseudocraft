use crate::{Span, mandates::intersects};

/// Sorted by geometry and original ID. The prefix end is used only to
/// eliminate provably exterior intervals, never to arbitrate intersections.
pub(crate) struct IntervalIndex {
    rows: Vec<(Span, usize)>,
    max_end: Vec<usize>,
}
impl IntervalIndex {
    pub fn new(spans: impl IntoIterator<Item = Span>) -> Self {
        let mut rows: Vec<_> = spans.into_iter().enumerate().map(|(i, s)| (s, i)).collect();
        rows.sort_unstable();
        let mut end = 0;
        let max_end = rows
            .iter()
            .map(|(s, _)| {
                end = end.max(s.end);
                end
            })
            .collect();
        Self { rows, max_end }
    }
    pub fn overlapping(&self, span: Span) -> impl Iterator<Item = usize> + '_ {
        let a = self.max_end.partition_point(|&e| e <= span.start);
        let b = self.rows.partition_point(|(s, _)| s.start < span.end);
        self.rows[a.min(b)..b]
            .iter()
            .filter(move |(s, _)| intersects(*s, span))
            .map(|(_, i)| *i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_equivalence_for_crossing_contained_and_touching_intervals() {
        let span = |start, end| Span { start, end };
        let all = [
            span(55, 56),
            span(1, 9),
            span(2, 74),
            span(8, 10),
            span(55, 56),
            span(0, 1),
        ];
        let index = IntervalIndex::new(all);
        for a in 0..80 {
            for b in a + 1..80 {
                let x = span(a, b);
                let mut slow: Vec<_> = all
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, r)| intersects(*r, x))
                    .map(|(k, r)| (r, k))
                    .collect();
                slow.sort_unstable();
                assert_eq!(
                    slow.into_iter().map(|(_, i)| i).collect::<Vec<_>>(),
                    index.overlapping(x).collect::<Vec<_>>()
                );
            }
        }
    }
}
