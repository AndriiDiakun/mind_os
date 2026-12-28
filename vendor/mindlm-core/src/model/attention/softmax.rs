#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use core::arch::x86_64::*;

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use super::simd::horizontal_sum;

pub(super) fn softmax(values: &mut [f32]) {
    let mut max = f32::NEG_INFINITY;
    for &value in values.iter() {
        if value > max {
            max = value;
        }
    }

    let mut sum = 0f32;
    for value in values.iter_mut() {
        let exponent = libm::expf(*value - max);
        *value = exponent;
        sum += exponent;
    }

    let inverse = 1.0 / sum;
    for value in values.iter_mut() {
        *value *= inverse;
    }
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn softmax_avx2(values: &mut [f32]) {
    let mut max = f32::NEG_INFINITY;
    for &value in values.iter() {
        if value > max {
            max = value;
        }
    }
    let log2e = core::f32::consts::LOG2_E;
    let max_v = _mm256_set1_ps(max);
    let log2e_v = _mm256_set1_ps(log2e);
    let half = _mm256_set1_ps(0.5);
    let min_y = _mm256_set1_ps(-126.0);
    let mut sum_v = _mm256_setzero_ps();
    let mut index = 0usize;
    let len = values.len();
    let ptr = values.as_mut_ptr();
    while index + 8 <= len {
        let x = _mm256_loadu_ps(ptr.add(index));
        let diff = _mm256_sub_ps(x, max_v);
        let y = _mm256_max_ps(_mm256_mul_ps(diff, log2e_v), min_y);
        let n = _mm256_floor_ps(_mm256_add_ps(y, half));
        let f = _mm256_sub_ps(y, n);
        let z = _mm256_mul_ps(f, _mm256_set1_ps(core::f32::consts::LN_2));
        let mut p = _mm256_fmadd_ps(_mm256_set1_ps(1.0 / 720.0), z, _mm256_set1_ps(1.0 / 120.0));
        p = _mm256_fmadd_ps(p, z, _mm256_set1_ps(1.0 / 24.0));
        p = _mm256_fmadd_ps(p, z, _mm256_set1_ps(1.0 / 6.0));
        p = _mm256_fmadd_ps(p, z, _mm256_set1_ps(0.5));
        p = _mm256_fmadd_ps(p, z, _mm256_set1_ps(1.0));
        p = _mm256_fmadd_ps(p, z, _mm256_set1_ps(1.0));
        let n_i = _mm256_cvtps_epi32(n);
        let scale = _mm256_castsi256_ps(_mm256_slli_epi32(
            _mm256_add_epi32(n_i, _mm256_set1_epi32(127)),
            23,
        ));
        let exponent = _mm256_mul_ps(p, scale);
        _mm256_storeu_ps(ptr.add(index), exponent);
        sum_v = _mm256_add_ps(sum_v, exponent);
        index += 8;
    }
    let mut sum = horizontal_sum(sum_v);
    while index < len {
        let exponent = libm::expf(*ptr.add(index) - max);
        *ptr.add(index) = exponent;
        sum += exponent;
        index += 1;
    }
    let inverse = 1.0 / sum;
    let inverse_v = _mm256_set1_ps(inverse);
    let mut index = 0usize;
    while index + 8 <= len {
        let value = _mm256_loadu_ps(ptr.add(index));
        _mm256_storeu_ps(ptr.add(index), _mm256_mul_ps(value, inverse_v));
        index += 8;
    }
    while index < len {
        *ptr.add(index) *= inverse;
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::softmax;

    #[test]
    fn extreme_values_stay_finite_and_sum_to_one() {
        let mut values = [1000.0f32, -1000.0, 999.0, 0.0];
        softmax(&mut values);
        assert!(values.iter().all(|value| value.is_finite()));
        let sum: f32 = values.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5, "sum {sum}");
        assert!(values[0] > 0.5);
        assert!(values[1] < 1e-6);
    }
}
