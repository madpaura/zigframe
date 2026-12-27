// Separable resampler rows. Coefficients are Q12.
#include <stdint.h>
#include <string.h>
#ifdef __aarch64__
#include <arm_neon.h>
#else
#include <emmintrin.h>
#endif
#define INL static inline __attribute__((always_inline))

// out = sum(rows[k] * c[k]), kept at 6 extra bits of precision.
INL void vrow(const uint8_t *const *rows, const int16_t *c, int n, int w, int16_t *restrict o) {
    if (n == 1) { for (int x = 0; x < w; x++) o[x] = rows[0][x] << 6; return; }
    int32_t t[256];
    for (int x0 = 0; x0 < w; x0 += 256) {
        int m = w - x0 < 256 ? w - x0 : 256;
        for (int x = 0; x < m; x++) t[x] = 32;
        for (int k = 0; k < n; k++) {
            const uint8_t *restrict r = rows[k] + x0; int ck = c[k];
            for (int x = 0; x < m; x++) t[x] += r[x] * ck;
        }
        for (int x = 0; x < m; x++) o[x0 + x] = (int16_t)(t[x] >> 6);
    }
}
#ifdef __aarch64__
void zr_vrow(const uint8_t *const *r, const int16_t *c, int n, int w, int16_t *o) { vrow(r, c, n, w, o); }
#else
__attribute__((target("avx2"), noinline)) static void vrow_avx(const uint8_t *const *r, const int16_t *c, int n, int w, int16_t *o) { vrow(r, c, n, w, o); }

void zr_vrow(const uint8_t *const *r, const int16_t *c, int n, int w, int16_t *o) {
    if (__builtin_cpu_supports("avx2")) vrow_avx(r, c, n, w, o); else vrow(r, c, n, w, o);
}
#endif

// n is a multiple of 4; pos[x] is the first source sample for output x.
#ifdef __aarch64__
INL int32x4_t dot(const int16_t *s, const int16_t *c, int n) {
    int32x4_t a = vmull_s16(vld1_s16(s), vld1_s16(c));
    for (int k = 4; k < n; k += 4) a = vmlal_s16(a, vld1_s16(s + k), vld1_s16(c + k));
    return a;
}
INL int hrow4(const int16_t *s, const int32_t *pos, const int16_t *c, int n, int w, uint8_t *o) {
    int x = 0;
    for (; x + 4 <= w; x += 4, c += 4 * n) {
        int32x4_t a = vpaddq_s32(dot(s + pos[x], c, n), dot(s + pos[x + 1], c + n, n));
        int32x4_t b = vpaddq_s32(dot(s + pos[x + 2], c + 2 * n, n), dot(s + pos[x + 3], c + 3 * n, n));
        int16x4_t v = vqmovn_s32(vrshrq_n_s32(vpaddq_s32(a, b), 18));
        vst1_lane_u32((uint32_t *)(void *)(o + x), vreinterpret_u32_u8(vqmovun_s16(vcombine_s16(v, v))), 0);
    }
    return x;
}
#else
INL __m128i dot(const int16_t *s, const int16_t *c, int n) {
    __m128i a;
    if (n == 4) return _mm_madd_epi16(_mm_loadl_epi64((const __m128i *)s), _mm_loadl_epi64((const __m128i *)c));
    a = _mm_madd_epi16(_mm_loadu_si128((const __m128i *)s), _mm_loadu_si128((const __m128i *)c));
    for (int k = 8; k < n; k += 8)
        a = _mm_add_epi32(a, _mm_madd_epi16(_mm_loadu_si128((const __m128i *)(s + k)), _mm_loadu_si128((const __m128i *)(c + k))));
    return _mm_add_epi32(a, _mm_unpackhi_epi64(a, a));
}
INL int hrow4(const int16_t *s, const int32_t *pos, const int16_t *c, int n, int w, uint8_t *o) {
    const __m128i half = _mm_set1_epi32(1 << 17);
    int x = 0;
    for (; x + 4 <= w; x += 4, c += 4 * n) {
        __m128i a = _mm_unpacklo_epi32(dot(s + pos[x], c, n), dot(s + pos[x + 1], c + n, n));
        __m128i b = _mm_unpacklo_epi32(dot(s + pos[x + 2], c + 2 * n, n), dot(s + pos[x + 3], c + 3 * n, n));
        __m128i v = _mm_add_epi32(_mm_unpacklo_epi64(a, b), _mm_unpackhi_epi64(a, b));
        v = _mm_srai_epi32(_mm_add_epi32(v, half), 18);
        v = _mm_packus_epi16(_mm_packs_epi32(v, v), v);
        int32_t r = _mm_cvtsi128_si32(v);
        memcpy(o + x, &r, 4);
    }
    return x;
}
#endif
INL void hrow(const int16_t *s, const int32_t *pos, const int16_t *c, int n, int w, uint8_t *o) {
    int x = hrow4(s, pos, c, n, w, o);
    c += x * n;
    for (; x < w; x++, c += n) {
        int32_t t = 1 << 17;
        for (int k = 0; k < n; k++) t += s[pos[x] + k] * c[k];
        t >>= 18;
        o[x] = t < 0 ? 0 : t > 255 ? 255 : t;
    }
}
// n is 4 or a multiple of 8.
void zr_hrow(const int16_t *s, const int32_t *pos, const int16_t *c, int n, int w, uint8_t *o) {
    if (n == 4) hrow(s, pos, c, 4, w, o);
    else if (n == 8) hrow(s, pos, c, 8, w, o);
    else hrow(s, pos, c, n, w, o);
}
