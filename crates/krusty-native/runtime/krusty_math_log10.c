#include "krusty_math.h"

/* `log10` from fdlibm (https://www.netlib.org/fdlibm) and its float version from newlib 4.4.0
 * (converted by Ian Lance Taylor, Cygnus Support), each over this runtime's `ln`. Modified: the
 * names and the word access macros. */

/*
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunSoft, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 */

/* log10(x)
 * Return the base 10 logarithm of x
 *
 * Method :
 *	Let log10_2hi = leading 40 bits of log10(2) and
 *	    log10_2lo = log10(2) - log10_2hi,
 *	    ivln10   = 1/log(10) rounded.
 *	Then
 *		n = ilogb(x),
 *		if(n<0)  n = n+1;
 *		x = scalbn(x,-n);
 *		log10(x) := n*log10_2hi + (n*log10_2lo + ivln10*log(x))
 *
 * Note 1:
 *	To guarantee log10(10**n)=n, where 10**n is normal, the rounding
 *	mode must set to Round-to-Nearest.
 * Note 2:
 *	[1/log(10)] rounded to 53 bits has error  .198   ulps;
 *	log10 is monotonic at all binary break points.
 *
 * Special cases:
 *	log10(x) is NaN with signal if x < 0;
 *	log10(+INF) is +INF with no signal; log10(0) is -INF with signal;
 *	log10(NaN) is that NaN with no signal;
 *	log10(10**N) = N  for N=0,1,...,22.
 *
 * Constants:
 * The hexadecimal values are the intended ones for the following constants.
 * The decimal values may be used, provided that the compiler will convert
 * from decimal to binary accurately enough to produce the hexadecimal values
 * shown.
 */

static const double
two54_log10      =  1.80143985094819840000e+16, /* 0x43500000, 0x00000000 */
ivln10_log10     =  4.34294481903251816668e-01, /* 0x3FDBCB7B, 0x1526E50E */
log10_2hi_log10  =  3.01029995663611771306e-01, /* 0x3FD34413, 0x509F6000 */
log10_2lo_log10  =  3.69423907715893078616e-13; /* 0x3D59FEF3, 0x11F12B36 */

static double zero_log10   =  0.0;

	double Kotlin_math_log10(double x)
{
	double y,z;
	int i,k,hx;
	unsigned lx;

	hx = HIGH_WORD(x);	/* high word of x */
	lx = LOW_WORD(x);	/* low word of x */

        k=0;
        if (hx < 0x00100000) {                  /* x < 2**-1022  */
            if (((hx&0x7fffffff)|lx)==0)
                return -two54_log10/zero_log10;             /* log(+-0)=-inf */
            if (hx<0) return (x-x)/zero_log10;        /* log(-#) = NaN */
            k -= 54; x *= two54_log10; /* subnormal number, scale up x */
            hx = HIGH_WORD(x);                /* high word of x */
        }
	if (hx >= 0x7ff00000) return x+x;
	k += (hx>>20)-1023;
	i  = ((unsigned)k&0x80000000)>>31;
        hx = (hx&0x000fffff)|((0x3ff-i)<<20);
        y  = (double)(k+i);
        SET_HIGH_WORD(x, hx);
	z  = y*log10_2lo_log10 + ivln10_log10*Kotlin_math_ln(x);
	return  z+y*log10_2hi_log10;
}

/* ef_log10.c -- float version of e_log10.c.
 * Conversion to float by Ian Lance Taylor, Cygnus Support, ian@cygnus.com.
 */

/*
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunPro, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 */

static const float
two25_log10f      =  3.3554432000e+07, /* 0x4c000000 */
ivln10_log10f     =  4.3429449201e-01, /* 0x3ede5bd9 */
log10_2hi_log10f  =  3.0102920532e-01, /* 0x3e9a2080 */
log10_2lo_log10f  =  7.9034151668e-07; /* 0x355427db */

static const float zero_log10f   =  0.0;

	float Kotlin_math_log10f(float x)
{
	float y,z;
	int32_t i,k,hx;

	GET_FLOAT_WORD(hx,x);

        k=0;
        if ((hx&0x7fffffff) == 0)
            return -two25_log10f/zero_log10f;             /* log(+-0)=-inf */
        if (hx<0) return (x-x)/zero_log10f;        /* log(-#) = NaN */
	if ((hx) >= 0x7f800000) return x+x;
        if ((hx) < 0x00800000) {
            k -= 25; x *= two25_log10f; /* subnormal number, scale up x */
	    GET_FLOAT_WORD(hx,x);
        }
	k += (hx>>23)-127;
	i  = ((uint32_t)k&0x80000000)>>31;
        hx = (hx&0x007fffff)|((0x7f-i)<<23);
        y  = (float)(k+i);
	SET_FLOAT_WORD(x,hx);
	z  = y*log10_2lo_log10f + ivln10_log10f*Kotlin_math_lnf(x);
	return  z+y*log10_2hi_log10f;
}
