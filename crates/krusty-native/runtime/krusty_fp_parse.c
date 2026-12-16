#include "krusty_rt.h"

/* `FloatingPointParser.parseDoubleImpl` and `parseFloatImpl`: the standard library hands over the
 * digits of a non-negative integer and a power of ten, and the answer is the binary value nearest
 * to digits * 10^exponent, ties to even. The product is exact in arithmetic over 32-bit words, so
 * no step before the final rounding loses a bit: a quotient of 62 or more bits plus the "was there
 * a remainder" flag decides every rounding, subnormals included. */

#define FP_WORDS 160
#define FP_MAX_DIGITS 800

typedef struct {
	uint32_t w[FP_WORDS];
	int n; /* words in use; the top word is nonzero, or n == 0 for zero */
} fp_big;

static void big_trim(fp_big *a) {
	while (a->n > 0 && a->w[a->n - 1] == 0) {
		a->n--;
	}
}

static int big_bits(const fp_big *a) {
	if (a->n == 0) {
		return 0;
	}
	uint32_t top = a->w[a->n - 1];
	int bits = 0;
	while (top != 0) {
		bits++;
		top >>= 1;
	}
	return (a->n - 1) * 32 + bits;
}

static int big_mul_small(fp_big *a, uint32_t factor, uint32_t add) {
	uint64_t carry = add;
	for (int i = 0; i < a->n; i++) {
		uint64_t cell = (uint64_t)a->w[i] * factor + carry;
		a->w[i] = (uint32_t)cell;
		carry = cell >> 32;
	}
	if (carry != 0) {
		if (a->n >= FP_WORDS) {
			return 0;
		}
		a->w[a->n++] = (uint32_t)carry;
	}
	return 1;
}

/* a = a << bits, written word by word from the top so the source is never overwritten early. */
static int big_shl(fp_big *a, int bits) {
	if (a->n == 0 || bits == 0) {
		return 1;
	}
	int words = bits / 32;
	int rest = bits % 32;
	int length = a->n + words + 1;
	if (length > FP_WORDS) {
		return 0;
	}
	for (int i = length - 1; i >= 0; i--) {
		int src = i - words;
		uint64_t high = (src >= 0 && src < a->n) ? a->w[src] : 0;
		uint64_t low = (src - 1 >= 0 && src - 1 < a->n) ? a->w[src - 1] : 0;
		uint64_t cell = (high << rest) | (rest != 0 ? (low >> (32 - rest)) : 0);
		a->w[i] = (uint32_t)cell;
	}
	a->n = length;
	big_trim(a);
	return 1;
}

static int big_compare(const fp_big *a, const fp_big *b) {
	if (a->n != b->n) {
		return a->n < b->n ? -1 : 1;
	}
	for (int i = a->n - 1; i >= 0; i--) {
		if (a->w[i] != b->w[i]) {
			return a->w[i] < b->w[i] ? -1 : 1;
		}
	}
	return 0;
}

static void big_sub(fp_big *a, const fp_big *b) {
	int64_t borrow = 0;
	for (int i = 0; i < a->n; i++) {
		int64_t cell = (int64_t)a->w[i] - (i < b->n ? (int64_t)b->w[i] : 0) - borrow;
		borrow = cell < 0;
		a->w[i] = (uint32_t)(cell + (borrow ? ((int64_t)1 << 32) : 0));
	}
	big_trim(a);
}

/* The value as (q, exp2, sticky): digits * 10^exponent = (q + fraction) * 2^exp2, where the
 * fraction is nonzero exactly when sticky is. Returns 0 when the arithmetic would not fit, which
 * the caller's decimal-magnitude bounds rule out. */
static int fp_scale(fp_big *digits, int exponent, uint64_t *q, int *exp2, int *sticky) {
	*sticky = 0;
	if (exponent >= 0) {
		for (int i = 0; i < exponent; i++) {
			if (!big_mul_small(digits, 10, 0)) {
				return 0;
			}
		}
		int bits = big_bits(digits);
		int drop = bits > 63 ? bits - 63 : 0;
		uint64_t top = 0;
		for (int bit = bits - 1; bit >= drop; bit--) {
			top = (top << 1) | ((digits->w[bit / 32] >> (bit % 32)) & 1);
		}
		for (int bit = 0; bit < drop && !*sticky; bit++) {
			*sticky = (digits->w[bit / 32] >> (bit % 32)) & 1;
		}
		*q = top;
		*exp2 = drop;
		return 1;
	}
	fp_big divisor;
	divisor.n = 1;
	divisor.w[0] = 1;
	for (int i = 0; i < -exponent; i++) {
		if (!big_mul_small(&divisor, 10, 0)) {
			return 0;
		}
	}
	int scale = big_bits(&divisor) - big_bits(digits) + 62;
	fp_big dividend = *digits;
	if (scale >= 0) {
		if (!big_shl(&dividend, scale)) {
			return 0;
		}
	} else if (!big_shl(&divisor, -scale)) {
		return 0;
	}
	uint64_t quotient = 0;
	for (int i = 62; i >= 0; i--) {
		fp_big shifted = divisor;
		if (!big_shl(&shifted, i)) {
			return 0;
		}
		quotient <<= 1;
		if (big_compare(&dividend, &shifted) >= 0) {
			big_sub(&dividend, &shifted);
			quotient |= 1;
		}
	}
	*q = quotient;
	*sticky = dividend.n != 0;
	*exp2 = -scale;
	return 1;
}

/* Round (q + fraction) * 2^exp2 to a binary format with `precision` significand bits and a
 * smallest normal exponent of `min_exponent`. Returns the significand and its exponent of the
 * unit in the last place. */
static void fp_round(uint64_t q, int exp2, int sticky, int precision, int min_exponent,
                     uint64_t *significand, int *unit) {
	int q_bits = 0;
	for (uint64_t t = q; t != 0; t >>= 1) {
		q_bits++;
	}
	int top = q_bits - 1 + exp2;
	int ulp = top - (precision - 1);
	if (ulp < min_exponent - (precision - 1)) {
		ulp = min_exponent - (precision - 1);
	}
	int shift = ulp - exp2;
	uint64_t m;
	if (shift <= 0) {
		m = q << (-shift);
	} else if (shift >= 64) {
		m = 0;
	} else {
		m = q >> shift;
		uint64_t rest = q & ((((uint64_t)1) << shift) - 1);
		uint64_t half = ((uint64_t)1) << (shift - 1);
		if (rest > half || (rest == half && (sticky || (m & 1)))) {
			m++;
		}
	}
	if (m == (((uint64_t)1) << precision)) {
		m >>= 1;
		ulp++;
	}
	*significand = m;
	*unit = ulp;
}

static int fp_read(KRef text, int exponent, uint64_t *q, int *exp2, int *sticky) {
	kt_int length = kt_string_length(text);
	fp_big digits;
	digits.n = 0;
	kt_int index = 0;
	while (index < length && kt_string_get(text, index) == '0') {
		index++;
	}
	kt_int end = length;
	while (end > index && kt_string_get(text, end - 1) == '0') {
		end--;
		exponent++;
	}
	if (index == end) {
		return 0;
	}
	int taken = 0;
	int extra = 0;
	for (kt_int i = index; i < end; i++) {
		if (taken < FP_MAX_DIGITS) {
			if (!big_mul_small(&digits, 10, (uint32_t)(kt_string_get(text, i) - '0'))) {
				return 0;
			}
			taken++;
		} else {
			extra = 1;
			exponent++;
		}
	}
	int magnitude = taken + exponent;
	if (extra) {
		/* The digits cut off are not all zero (the tail was trimmed of zeros), so the value is a
		 * little above the kept prefix: a trailing 1 stands for that without moving any tie. */
		big_mul_small(&digits, 10, 1);
		exponent--;
	}
	big_trim(&digits);
	if (magnitude > 330) {
		*q = 0;
		*exp2 = 100000;
		*sticky = 0;
		return 1;
	}
	if (magnitude < -360) {
		return 0;
	}
	return fp_scale(&digits, exponent, q, exp2, sticky);
}

kt_double Kotlin_native_FloatingPointParser_parseDoubleImpl(KRef text, kt_int exponent) {
	uint64_t q;
	int exp2;
	int sticky;
	if (!fp_read(text, exponent, &q, &exp2, &sticky)) {
		return 0.0;
	}
	if (exp2 == 100000) {
		return 1.0 / 0.0;
	}
	uint64_t m;
	int unit;
	fp_round(q, exp2, sticky, 53, -1022, &m, &unit);
	uint64_t bits;
	if (m < (((uint64_t)1) << 52)) {
		bits = m;
	} else {
		int biased = unit + 52 + 1023;
		if (biased >= 0x7ff) {
			return 1.0 / 0.0;
		}
		bits = ((uint64_t)biased << 52) | (m & ((((uint64_t)1) << 52) - 1));
	}
	double result;
	memcpy(&result, &bits, sizeof result);
	return result;
}

kt_float Kotlin_native_FloatingPointParser_parseFloatImpl(KRef text, kt_int exponent) {
	uint64_t q;
	int exp2;
	int sticky;
	if (!fp_read(text, exponent, &q, &exp2, &sticky)) {
		return 0.0f;
	}
	if (exp2 == 100000) {
		return 1.0f / 0.0f;
	}
	uint64_t m;
	int unit;
	fp_round(q, exp2, sticky, 24, -126, &m, &unit);
	uint32_t bits;
	if (m < (((uint64_t)1) << 23)) {
		bits = (uint32_t)m;
	} else {
		int biased = unit + 23 + 127;
		if (biased >= 0xff) {
			return 1.0f / 0.0f;
		}
		bits = ((uint32_t)biased << 23) | ((uint32_t)m & 0x7fffff);
	}
	float result;
	memcpy(&result, &bits, sizeof result);
	return result;
}

/* The hexadecimal parser builds the bit pattern of its answer and reinterprets it. */
kt_float Kotlin_native_int_bits_to_float(kt_int bits) {
	float result;
	memcpy(&result, &bits, sizeof result);
	return result;
}

kt_double Kotlin_native_long_bits_to_double(kt_long bits) {
	double result;
	memcpy(&result, &bits, sizeof result);
	return result;
}
