//! Clustering a dimer search's minima by structure: k-means over each minimum's sorted
//! distances between A's and B's heavy atoms (its [`Fingerprint`]'s, which do not change when
//! the dimer is moved or turned, its atoms renumbered, or two copies swapped).
//!
//! The number of clusters is the user's, or chosen by the mean silhouette. Runs are seeded, so
//! the same minima give the same clusters; clusters are numbered by their lowest minimum.

use super::search::Fingerprint;
use super::search::Rng;

/// The most clusters tried when the number is chosen automatically.
pub const AUTO_MAX: usize = 10;

/// Starts of k-means for each number of clusters (the one with the least spread kept).
const RESTARTS: u64 = 8;

/// Iterations of one k-means run at most.
const ITERATIONS: usize = 100;

/// The minima's clusters.
#[derive(Debug, Clone, PartialEq)]
pub struct Clusters {
    /// Each minimum's cluster, in the minima's order: 0 is the cluster of the first (lowest)
    /// minimum, 1 that of the first one not in it, and so on.
    pub of: Vec<usize>,
    /// How many clusters there are.
    pub count: usize,
    /// The mean silhouette (−1 to 1: near 1, clusters well apart), when there are 2 or more
    /// clusters and fewer than the minima.
    pub silhouette: Option<f64>,
}

impl Clusters {
    /// The minima in cluster `c`, in the minima's order.
    pub fn members(&self, c: usize) -> impl Iterator<Item = usize> + '_ {
        self.of
            .iter()
            .enumerate()
            .filter(move |&(_, &o)| o == c)
            .map(|(i, _)| i)
    }
}

/// The clusters of minima whose fingerprints are `prints`, lowest first: into `k` clusters, or
/// as many (up to [`AUTO_MAX`]) as give the best mean silhouette when `k` is `None`. `None`
/// when there are no minima, or their fingerprints cannot be compared.
pub fn cluster(prints: &[&Fingerprint], k: Option<usize>) -> Option<Clusters> {
    let points: Vec<&[f64]> = prints.iter().map(|p| p.between()).collect();
    let n = points.len();
    let dim = points.first()?.len();
    if dim == 0 || points.iter().any(|p| p.len() != dim) {
        return None;
    }
    let distances = pairwise(&points);
    let (of, silhouette) = match k {
        Some(k) => {
            let of = kmeans(&points, k.clamp(1, n));
            let s = silhouette(&distances, &of);
            (of, s)
        }
        None if n < 3 => (vec![0; n], None),
        None => (2..=AUTO_MAX.min(n - 1))
            .map(|k| {
                let of = kmeans(&points, k);
                let s = silhouette(&distances, &of);
                (of, s)
            })
            .max_by(|a, b| {
                a.1.unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&b.1.unwrap_or(f64::NEG_INFINITY))
            })?,
    };
    let of = renumbered(&of);
    let count = of.iter().max().map_or(0, |m| m + 1);
    Some(Clusters {
        of,
        count,
        silhouette,
    })
}

fn squared(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

fn pairwise(points: &[&[f64]]) -> Vec<Vec<f64>> {
    let n = points.len();
    let mut d = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in i + 1..n {
            let v = squared(points[i], points[j]).sqrt();
            d[i][j] = v;
            d[j][i] = v;
        }
    }
    d
}

/// Each point's cluster of `k`: the best of [`RESTARTS`] seeded k-means++ runs.
fn kmeans(points: &[&[f64]], k: usize) -> Vec<usize> {
    let n = points.len();
    if k <= 1 || n <= 1 {
        return vec![0; n];
    }
    if k >= n {
        return (0..n).collect();
    }
    (0..RESTARTS)
        .map(|start| {
            lloyd(
                points,
                seeds(points, k, &mut Rng::new(0x6B6D_6561_6E73, start)),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(of, _)| of)
        .unwrap_or_else(|| vec![0; n])
}

/// k-means++ seeding: each centre drawn with a chance proportional to the squared distance to
/// the nearest centre drawn so far.
fn seeds(points: &[&[f64]], k: usize, rng: &mut Rng) -> Vec<Vec<f64>> {
    let n = points.len();
    let first = ((rng.unit() * n as f64) as usize).min(n - 1);
    let mut centres = vec![points[first].to_vec()];
    while centres.len() < k {
        let near: Vec<f64> = points
            .iter()
            .map(|p| {
                centres
                    .iter()
                    .map(|c| squared(p, c))
                    .fold(f64::INFINITY, f64::min)
            })
            .collect();
        let total: f64 = near.iter().sum();
        let next = if total > 0.0 {
            let mut left = rng.unit() * total;
            near.iter()
                .position(|&d| {
                    left -= d;
                    left < 0.0
                })
                .unwrap_or(n - 1)
        } else {
            centres.len().min(n - 1)
        };
        centres.push(points[next].to_vec());
    }
    centres
}

/// Lloyd's iterations from `centres`: each point's cluster, and the sum of squared distances
/// to the centres.
fn lloyd(points: &[&[f64]], mut centres: Vec<Vec<f64>>) -> (Vec<usize>, f64) {
    let n = points.len();
    let k = centres.len();
    let dim = points[0].len();
    let mut of = vec![usize::MAX; n];
    for _ in 0..ITERATIONS {
        let mut moved = false;
        for (i, p) in points.iter().enumerate() {
            let best = (0..k)
                .min_by(|&a, &b| squared(p, &centres[a]).total_cmp(&squared(p, &centres[b])))
                .unwrap_or(0);
            if of[i] != best {
                of[i] = best;
                moved = true;
            }
        }
        if !moved {
            break;
        }
        let mut sums = vec![vec![0.0; dim]; k];
        let mut counts = vec![0usize; k];
        for (p, &c) in points.iter().zip(&of) {
            counts[c] += 1;
            for (s, x) in sums[c].iter_mut().zip(p.iter()) {
                *s += x;
            }
        }
        for c in 0..k {
            if counts[c] > 0 {
                centres[c] = sums[c].iter().map(|s| s / counts[c] as f64).collect();
            } else {
                // An empty cluster takes the point farthest from its centre.
                let far = (0..n)
                    .max_by(|&a, &b| {
                        squared(points[a], &centres[of[a]])
                            .total_cmp(&squared(points[b], &centres[of[b]]))
                    })
                    .unwrap_or(0);
                centres[c] = points[far].to_vec();
            }
        }
    }
    let spread = points
        .iter()
        .zip(&of)
        .map(|(p, &c)| squared(p, &centres[c]))
        .sum();
    (of, spread)
}

/// The mean silhouette of the clustering `of` over the points' `distances`; `None` with fewer
/// than 2 clusters or as many clusters as points.
fn silhouette(distances: &[Vec<f64>], of: &[usize]) -> Option<f64> {
    let n = of.len();
    let k = of.iter().max().map_or(0, |m| m + 1);
    if k < 2 || k >= n {
        return None;
    }
    let mut total = 0.0;
    for i in 0..n {
        let mut sum = vec![0.0; k];
        let mut count = vec![0usize; k];
        for j in 0..n {
            if j != i {
                sum[of[j]] += distances[i][j];
                count[of[j]] += 1;
            }
        }
        if count[of[i]] == 0 {
            // Alone in its cluster: 0 by convention.
            continue;
        }
        let a = sum[of[i]] / count[of[i]] as f64;
        let b = (0..k)
            .filter(|&c| c != of[i] && count[c] > 0)
            .map(|c| sum[c] / count[c] as f64)
            .fold(f64::INFINITY, f64::min);
        let s = if a.max(b) > 0.0 {
            (b - a) / a.max(b)
        } else {
            0.0
        };
        total += s;
    }
    Some(total / n as f64)
}

/// `of` with the clusters numbered in the order they first appear.
fn renumbered(of: &[usize]) -> Vec<usize> {
    let mut map: Vec<Option<usize>> = vec![None; of.iter().max().map_or(0, |m| m + 1)];
    let mut next = 0;
    of.iter()
        .map(|&c| {
            *map[c].get_or_insert_with(|| {
                next += 1;
                next - 1
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(between: &[f64]) -> Fingerprint {
        Fingerprint::from_between(between.to_vec())
    }

    /// Two groups well apart are found automatically, numbered by their first member.
    #[test]
    fn two_groups_are_found_automatically() {
        let prints = [
            print(&[3.5, 4.0, 4.5]),
            print(&[6.0, 7.0, 8.0]),
            print(&[3.6, 4.1, 4.4]),
            print(&[6.1, 7.1, 8.2]),
            print(&[3.4, 3.9, 4.6]),
            print(&[5.9, 6.9, 7.9]),
        ];
        let refs: Vec<&Fingerprint> = prints.iter().collect();
        let c = cluster(&refs, None).unwrap();
        assert_eq!(c.count, 2);
        assert_eq!(c.of, [0, 1, 0, 1, 0, 1]);
        assert!(c.silhouette.unwrap() > 0.8, "{c:?}");
        assert_eq!(c.members(1).collect::<Vec<_>>(), [1, 3, 5]);
        assert_eq!(cluster(&refs, None), Some(c), "seeded: the same again");
    }

    /// A number of clusters given is kept (within 1 and the minima), and none is found for
    /// fingerprints that cannot be compared.
    #[test]
    fn a_given_number_is_kept() {
        let prints = [print(&[1.0]), print(&[2.0]), print(&[10.0]), print(&[11.0])];
        let refs: Vec<&Fingerprint> = prints.iter().collect();
        assert_eq!(cluster(&refs, Some(1)).unwrap().of, [0, 0, 0, 0]);
        assert_eq!(cluster(&refs, Some(2)).unwrap().of, [0, 0, 1, 1]);
        assert_eq!(cluster(&refs, Some(9)).unwrap().of, [0, 1, 2, 3]);
        assert_eq!(cluster(&refs[..2], None).unwrap().count, 1);
        let odd = [print(&[1.0]), print(&[1.0, 2.0])];
        assert!(cluster(&odd.iter().collect::<Vec<_>>(), None).is_none());
        assert!(cluster(&[], None).is_none());
    }
}
