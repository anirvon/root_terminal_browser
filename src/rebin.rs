use crate::reader::{AxisStats, Histogram};

// Group complete sets of regular bins. ROOT adds the final partial group to overflow.
fn group_bins(values: &[f64], factor: usize, overflow: f64) -> (Vec<f64>, f64) {
    let mut groups = values.chunks_exact(factor);
    let bins = groups.by_ref().map(|group| group.iter().sum()).collect();
    (bins, groups.remainder().iter().copied().sum::<f64>() + overflow)
}

impl Histogram {
    pub fn rebin(&self, factor: usize) -> Result<Self, &'static str> {
        if factor == 0 || factor > self.values.len() {
            return Err("Use a group size from 1 to the current number of bins.");
        }
        let (values, overflow) = group_bins(&self.values, factor, self.overflow);
        let mut sumw2 = Vec::new();
        if !self.sumw2.is_empty() {
            let last = self.values.len() + 1;
            if self.sumw2.len() != last + 1 {
                return Err("Invalid number of stored bin variances.");
            }
            let (variances, tail) = group_bins(&self.sumw2[1..last], factor, self.sumw2[last]);
            sumw2.push(self.sumw2[0]);
            sumw2.extend(variances);
            sumw2.push(tail);
        }
        if !overflow.is_finite() || !values.iter().chain(&sumw2).all(|x| x.is_finite()) {
            return Err("The sum exceeds the numeric range.");
        }
        let edges: Vec<_> = self.edges.iter().step_by(factor).copied().collect();
        let stats = if self.values.len() % factor == 0 { self.stats } else { binned_statistics(&values, &edges) };
        Ok(Self {
            edges, values, overflow, sumw2, stats,
            title: self.title.clone(), x_label: self.x_label.clone(), y_label: self.y_label.clone(),
            styles: self.styles,
            entries: self.entries, underflow: self.underflow, finite: self.finite, skipped: self.skipped,
        })
    }
}

// ROOT invalidates the original moments when an incomplete group moves into overflow.
pub(crate) fn binned_statistics(values: &[f64], edges: &[f64]) -> Option<AxisStats> {
    let total: f64 = values.iter().sum();
    if total == 0.0 { return Some(AxisStats { mean: 0.0, std_dev: 0.0 }); }
    let centers = edges.windows(2).map(|e| e[0] * 0.5 + e[1] * 0.5);
    let mean = centers.clone().zip(values).map(|(x, w)| x * (w / total)).sum::<f64>();
    let variance = centers.zip(values).map(|(x, w)| (x - mean).powi(2) * (w / total)).sum::<f64>();
    (total.is_finite() && mean.is_finite() && variance.is_finite()).then(|| AxisStats { mean, std_dev: variance.max(0.0).sqrt() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_fill_statistics_unless_last_group_goes_to_overflow() {
        let h = Histogram {
            edges: vec![0., 1., 2., 3., 4., 5., 6.], values: vec![1., 2., 3., 4., 5., 6.],
            stats: Some(AxisStats { mean: 3.9, std_dev: 1.3 }), ..Default::default()
        };
        let exact = h.rebin(2).unwrap();
        assert_eq!(exact.stats.unwrap().mean, 3.9);
        assert_eq!(exact.stats.unwrap().std_dev, 1.3);
        let partial = exact.rebin(2).unwrap();
        assert_eq!((partial.overflow, partial.stats.unwrap().mean, partial.stats.unwrap().std_dev), (11., 2., 0.));
    }
}
