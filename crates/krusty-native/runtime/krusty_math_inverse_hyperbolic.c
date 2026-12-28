#include "krusty_math.h"

/* `asinh`, `acosh` and `atanh` from fdlibm (https://www.netlib.org/fdlibm) and their float
 * versions from newlib 4.4.0 (converted by Ian Lance Taylor, Cygnus Support), over this runtime's
 * `ln` and `ln1p`. Modified: the names, the word access macros, and the two bounds between which the
 * float `asinh` uses its full formulas, which were found by comparing results with a libm in use. */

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

/* asinh(x)
 * Method :
 *	Based on
 *		asinh(x) = sign(x) * log [ |x| + sqrt(x*x+1) ]
 *	we have
 *	asinh(x) := x  if  1+x*x=1,
 *		 := sign(x)*(log(x)+ln2)) for large |x|, else
 *		 := sign(x)*log(2|x|+1/(|x|+sqrt(x*x+1))) if|x|>2, else
 *		 := sign(x)*log1p(|x| + x^2/(1 + sqrt(1+x^2)))
 */

static const double
one_asinh =  1.00000000000000000000e+00, /* 0x3FF00000, 0x00000000 */
ln2_asinh =  6.93147180559945286227e-01, /* 0x3FE62E42, 0xFEFA39EF */
huge_asinh=  1.00000000000000000000e+300;

	double Kotlin_math_asinh(double x)
{
	double t,w;
	int hx,ix;
	hx = HIGH_WORD(x);
	ix = hx&0x7fffffff;
	if(ix>=0x7ff00000) return x+x;	/* x is inf or NaN */
	if(ix< 0x3e300000) {	/* |x|<2**-28 */
	    if(huge_asinh+x>one_asinh) return x;	/* return x inexact except 0 */
	}
	if(ix>0x41b00000) {	/* |x| > 2**28 */
	    w = Kotlin_math_ln(fabs(x))+ln2_asinh;
	} else if (ix>0x40000000) {	/* 2**28 > |x| > 2.0 */
	    t = fabs(x);
	    w = Kotlin_math_ln(2.0*t+one_asinh/(__builtin_sqrt(x*x+one_asinh)+t));
	} else {		/* 2.0 > |x| > 2**-28 */
	    t = x*x;
	    w =Kotlin_math_ln1p(fabs(x)+t/(one_asinh+__builtin_sqrt(one_asinh+t)));
	}
	if(hx>0) return w; else return -w;
}

/* sf_asinh.c -- float version of s_asinh.c.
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
one_asinhf =  1.0000000000e+00, /* 0x3F800000 */
ln2_asinhf =  6.9314718246e-01, /* 0x3f317218 */
huge_asinhf=  1.0000000000e+30;

	float Kotlin_math_asinhf(float x)
{
	float t,w;
	int32_t hx,ix;
	GET_FLOAT_WORD(hx,x);
	ix = hx&0x7fffffff;
	if((ix) >= 0x7f800000) return x+x;	/* x is inf or NaN */
	if(ix< 0x38000000) {	/* |x|<2**-15 */
	    if(huge_asinhf+x>one_asinhf) return x;	/* return x inexact except 0 */
	}
	if(ix>0x47000000) {	/* |x| > 2**15 */
	    w = Kotlin_math_lnf(fabsf(x))+ln2_asinhf;
	} else if (ix>0x40000000) {	/* 2**15 > |x| > 2.0 */
	    t = fabsf(x);
	    w = Kotlin_math_lnf((float)2.0*t+one_asinhf/(__builtin_sqrtf(x*x+one_asinhf)+t));
	} else {		/* 2.0 > |x| > 2**-15 */
	    t = x*x;
	    w =Kotlin_math_ln1pf(fabsf(x)+t/(one_asinhf+__builtin_sqrtf(one_asinhf+t)));
	}
	if(hx>0) return w; else return -w;
}

/*
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunSoft, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 *
 */

/* acosh(x)
 * Method :
 *	Based on
 *		acosh(x) = log [ x + sqrt(x*x-1) ]
 *	we have
 *		acosh(x) := log(x)+ln2,	if x is large; else
 *		acosh(x) := log(2x-1/(sqrt(x*x-1)+x)) if x>2; else
 *		acosh(x) := log1p(t+sqrt(2.0*t+t*t)); where t=x-1.
 *
 * Special cases:
 *	acosh(x) is NaN with signal if x<1.
 *	acosh(NaN) is NaN without signal.
 */

static const double
one_acosh	= 1.0,
ln2_acosh	= 6.93147180559945286227e-01;  /* 0x3FE62E42, 0xFEFA39EF */

	double Kotlin_math_acosh(double x)
{
	double t;
	int hx;
	hx = HIGH_WORD(x);
	if(hx<0x3ff00000) {		/* x < 1 */
	    return (x-x)/(x-x);
	} else if(hx >=0x41b00000) {	/* x > 2**28 */
	    if(hx >=0x7ff00000) {	/* x is inf of NaN */
	        return x+x;
	    } else
		return Kotlin_math_ln(x)+ln2_acosh;	/* acosh(huge)=log(2x) */
	} else if(((hx-0x3ff00000)|LOW_WORD(x))==0) {
	    return 0.0;			/* acosh(1) = 0 */
	} else if (hx > 0x40000000) {	/* 2**28 > x > 2 */
	    t=x*x;
	    return Kotlin_math_ln(2.0*x-one_acosh/(x+__builtin_sqrt(t-one_acosh)));
	} else {			/* 1<x<2 */
	    t = x-one_acosh;
	    return Kotlin_math_ln1p(t+__builtin_sqrt(2.0*t+t*t));
	}
}

/* ef_acosh.c -- float version of e_acosh.c.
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
 *
 */

static const float
one_acoshf	= 1.0,
ln2_acoshf	= 6.9314718246e-01;  /* 0x3f317218 */

	float Kotlin_math_acoshf(float x)
{
	float t;
	int32_t hx;
	GET_FLOAT_WORD(hx,x);
	if(hx<0x3f800000) {		/* x < 1 */
	    return (x-x)/(x-x);
	} else if(hx >=0x4d800000) {	/* x > 2**28 */
	    if((hx) >= 0x7f800000) {	/* x is inf of NaN */
	        return x+x;
	    } else
		return Kotlin_math_lnf(x)+ln2_acoshf;	/* acosh(huge)=log(2x) */
	} else if (hx==0x3f800000) {
	    return 0.0;			/* acosh(1) = 0 */
	} else if (hx > 0x40000000) {	/* 2**28 > x > 2 */
	    t=x*x;
	    return Kotlin_math_lnf((float)2.0*x-one_acoshf/(x+__builtin_sqrtf(t-one_acoshf)));
	} else {			/* 1<x<2 */
	    t = x-one_acoshf;
	    return Kotlin_math_ln1pf(t+__builtin_sqrtf((float)2.0*t+t*t));
	}
}

/*
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunSoft, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 *
 */

/* atanh(x)
 * Method :
 *    1.Reduced x to positive by atanh(-x) = -atanh(x)
 *    2.For x>=0.5
 *                  1              2x                          x
 *	atanh(x) = --- * log(1 + -------) = 0.5 * log1p(2 * --------)
 *                  2             1 - x                      1 - x
 *
 * 	For x<0.5
 *	atanh(x) = 0.5*log1p(2x+2x*x/(1-x))
 *
 * Special cases:
 *	atanh(x) is NaN if |x| > 1 with signal;
 *	atanh(NaN) is that NaN with no signal;
 *	atanh(+-1) is +-INF with signal.
 *
 */

static const double one_atanh = 1.0, huge_atanh = 1e300;

static double zero_atanh = 0.0;

	double Kotlin_math_atanh(double x)
{
	double t;
	int hx,ix;
	unsigned lx;
	hx = HIGH_WORD(x);		/* high word */
	lx = LOW_WORD(x);		/* low word */
	ix = hx&0x7fffffff;
	if ((ix|((lx|(-lx))>>31))>0x3ff00000) /* |x|>1 */
	    return (x-x)/(x-x);
	if(ix==0x3ff00000)
	    return x/zero_atanh;
	if(ix<0x3e300000&&(huge_atanh+x)>zero_atanh) return x;	/* x<2**-28 */
	SET_HIGH_WORD(x, ix);		/* x <- |x| */
	if(ix<0x3fe00000) {		/* x < 0.5 */
	    t = x+x;
	    t = 0.5*Kotlin_math_ln1p(t+t*x/(one_atanh-x));
	} else
	    t = 0.5*Kotlin_math_ln1p((x+x)/(one_atanh-x));
	if(hx>=0) return t; else return -t;
}

/* ef_atanh.c -- float version of e_atanh.c.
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
 *
 */

static const float one_atanhf = 1.0, huge_atanhf = 1e30;

static const float zero_atanhf = 0.0;

	float Kotlin_math_atanhf(float x)
{
	float t;
	int32_t hx,ix;
	GET_FLOAT_WORD(hx,x);
	ix = hx&0x7fffffff;
	if (ix>0x3f800000) 		/* |x|>1 */
	    return (x-x)/(x-x);
	if(ix==0x3f800000)
	    return x/zero_atanhf;
	if(ix<0x31800000&&(huge_atanhf+x)>zero_atanhf) return x;	/* x<2**-28 */
	SET_FLOAT_WORD(x,ix);
	if(ix<0x3f000000) {		/* x < 0.5 */
	    t = x+x;
	    t = (float)0.5*Kotlin_math_ln1pf(t+t*x/(one_atanhf-x));
	} else
	    t = (float)0.5*Kotlin_math_ln1pf((x+x)/(one_atanhf-x));
	if(hx>=0) return t; else return -t;
}
