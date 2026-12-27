//! The load multiplies dense f64 matrices. The independent integer oracle
//! expands the dot product into sums of 1, k and k². Inputs have small dyadic
//! denominators and all intermediate values are exactly representable in f64.
use super::{Checked, black_box};

const N: usize = 16;
pub(super) const STEPS: u64 = 32;
type Matrix = [[f64; N]; N];

fn multiply(seed: i64) -> Matrix {
    let seed = black_box(seed);
    let mut a = [[0.; N]; N];
    let mut b = [[0.; N]; N];
    for i in 0..N {
        for j in 0..N {
            a[i][j] = ((i * i + 3 * j) as i64 + 17 * seed - 64) as f64 / 8.;
            b[i][j] = ((j * j + 7 * j) as i64 - (5 * i) as i64 - 19 * seed - 95) as f64 / 16.;
        }
    }
    let mut result = [[0.; N]; N];
    for (row, left) in result.iter_mut().zip(black_box(&a)) {
        for (scalar, right) in left.iter().zip(black_box(&b)) {
            for (cell, value) in row.iter_mut().zip(right) {
                *cell += scalar * value;
            }
        }
    }
    black_box(result)
}

fn verify(seed: i64, data: &Matrix) -> Checked<()> {
    for (i, row) in data.iter().enumerate() {
        let x = (i * i) as i64 + 17 * seed - 64;
        for (j, &cell) in row.iter().enumerate() {
            let y = (j * j + 7 * j) as i64 - 19 * seed - 95;
            // sum(k)=120, sum(k²)=1240 for k=0..15.
            let expected = (16 * x * y + (3 * y - 5 * x) * 120 - 15 * 1240) as f64 / 128.;
            if cell != expected {
                return Err(format!(
                    "матрица с параметром {seed}, строка {}, столбец {} · ожидалось {expected}, получено {cell}",
                    i + 1,
                    j + 1
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check(index: u64) -> Checked<u64> {
    let seed = (index % STEPS) as i64 - 16;
    verify(seed, &multiply(seed))?;
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_matrices_match_an_independent_integer_product() {
        for seed in -16..16 {
            let result = multiply(seed);
            verify(seed, &result).unwrap();
            for (i, row) in result.iter().enumerate() {
                for (j, &value) in row.iter().enumerate() {
                    let sum: i64 = (0..16)
                        .map(|k| {
                            ((i * i) as i64 - 64 + 17 * seed + 3 * k)
                                * ((j * j + 7 * j) as i64 - 95 - 19 * seed - 5 * k)
                        })
                        .sum();
                    assert_eq!(value * 128., sum as f64);
                }
            }
        }
    }
    #[test]
    fn reports_nonfinite_values_and_single_bit_errors_with_coordinates() {
        let mut data = multiply(3);
        for bad in [
            f64::from_bits(data[4][7].to_bits() ^ 1),
            f64::INFINITY,
            f64::NAN,
        ] {
            data[4][7] = bad;
            assert!(
                verify(3, &data)
                    .unwrap_err()
                    .contains("строка 5, столбец 8")
            );
        }
    }
}
