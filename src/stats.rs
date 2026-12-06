//! The summary of a run: order statistics over the samples.

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub n: usize,
    pub min: f64,
    pub p50: f64,
    pub mean: f64,
    pub p90: f64,
    pub p99: f64,
    pub max: f64,
    pub sd: f64,
}

/// The summary of the samples, or None when there are none.
pub fn summarize(samples: &[f64]) -> Option<Summary> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let mean = sorted.iter().sum::<f64>() / n as f64;
    let var = sorted.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64;
    Some(Summary {
        n,
        min: sorted[0],
        p50: percentile(&sorted, 50.0),
        mean,
        p90: percentile(&sorted, 90.0),
        p99: percentile(&sorted, 99.0),
        max: sorted[n - 1],
        sd: var.sqrt(),
    })
}

/// The nearest-rank percentile of sorted samples: the smallest sample with at least p% of
/// the samples at or below it.
fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_summarize() {
        assert_eq!(summarize(&[]), None);
    }

    #[test]
    fn one_to_a_hundred() {
        let xs: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        let s = summarize(&xs).unwrap();
        assert_eq!((s.n, s.min, s.max), (100, 1.0, 100.0));
        assert_eq!((s.p50, s.p90, s.p99), (50.0, 90.0, 99.0));
        assert_eq!(s.mean, 50.5);
        assert!((s.sd - 28.866).abs() < 0.001, "{}", s.sd);
    }

    #[test]
    fn a_single_sample_is_every_statistic() {
        let s = summarize(&[7.5]).unwrap();
        assert_eq!(
            (s.min, s.p50, s.p99, s.max, s.sd),
            (7.5, 7.5, 7.5, 7.5, 0.0)
        );
    }
}
