#include "krusty_math.h"

/* `sinh`, `cosh` and `tanh` from fdlibm (https://www.netlib.org/fdlibm) and their float versions
 * from newlib 4.4.0 (converted by Ian Lance Taylor, Cygnus Support), over this runtime's `exp` and
 * `expm1`. Modified: the names, the word access macros, and the bound from which the float versions
 * take `exp(|x|/2)` twice, which was found by comparing results with a libm in use. */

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

/* sinh(x)
 * Method :
 * mathematically sinh(x) if defined to be (exp(x)-exp(-x))/2
 *	1. Replace x by |x| (sinh(-x) = -sinh(x)).
 *	2.
 *		                                    E + E/(E+1)
 *	    0        <= x <= 22     :  sinh(x) := --------------, E=expm1(x)
 *			       			        2
 *
 *	    22       <= x <= lnovft :  sinh(x) := exp(x)/2
 *	    lnovft   <= x <= ln2ovft:  sinh(x) := exp(x/2)/2 * exp(x/2)
 *	    ln2ovft  <  x	    :  sinh(x) := x*shuge (overflow)
 *
 * Special cases:
 *	sinh(x) is |x| if x is +INF, -INF, or NaN.
 *	only sinh(0)=0 is exact for finite x.
 */

static const double one_sinh = 1.0, shuge_sinh = 1.0e307;

	double Kotlin_math_sinh(double x)
{
	double t,w,h;
	int ix,jx;
	unsigned lx;

    /* High word of |x|. */
	jx = HIGH_WORD(x);
	ix = jx&0x7fffffff;

    /* x is INF or NaN */
	if(ix>=0x7ff00000) return x+x;

	h = 0.5;
	if (jx<0) h = -h;
    /* |x| in [0,22], return sign(x)*0.5*(E+E/(E+1))) */
	if (ix < 0x40360000) {		/* |x|<22 */
	    if (ix<0x3e300000) 		/* |x|<2**-28 */
		if(shuge_sinh+x>one_sinh) return x;/* sinh(tiny) = tiny with inexact */
	    t = Kotlin_math_expm1(fabs(x));
	    if(ix<0x3ff00000) return h*(2.0*t-t*t/(t+one_sinh));
	    return h*(t+t/(t+one_sinh));
	}

    /* |x| in [22, log(maxdouble)] return 0.5*exp(|x|) */
	if (ix < 0x40862E42)  return h*Kotlin_math_exp(fabs(x));

    /* |x| in [log(maxdouble), overflowthresold] */
	lx = LOW_WORD(x);
	if (ix<0x408633CE || ((ix==0x408633ce)&&(lx<=(unsigned)0x8fb9f87d))) {
	    w = Kotlin_math_exp(0.5*fabs(x));
	    t = h*w;
	    return t*w;
	}

    /* |x| > overflowthresold, sinh(x) overflow */
	return x*shuge_sinh;
}

/* ef_sinh.c -- float version of e_sinh.c.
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

static const float one_sinhf = 1.0, shuge_sinhf = 1.0e37;

	float Kotlin_math_sinhf(float x)
{
	float t,w,h;
	int32_t ix,jx;

	GET_FLOAT_WORD(jx,x);
	ix = jx&0x7fffffff;

    /* x is INF or NaN */
	if((ix) >= 0x7f800000) return x+x;

	h = 0.5;
	if (jx<0) h = -h;
    /* |x| in [0,22], return sign(x)*0.5*(E+E/(E+1))) */
	if (ix < 0x41b00000) {		/* |x|<22 */
	    if (ix<0x31800000) 		/* |x|<2**-28 */
		if(shuge_sinhf+x>one_sinhf) return x;/* sinh(tiny) = tiny with inexact */
	    t = Kotlin_math_expm1f(fabsf(x));
	    if(ix<0x3f800000) return h*((float)2.0*t-t*t/(t+one_sinhf));
	    return h*(t+t/(t+one_sinhf));
	}

    /* |x| in [22, log(maxfloat)] return 0.5*exp(|x|) */
	if (ix<0x42b17180)  return h*Kotlin_math_expf(fabsf(x));

    /* |x| in [log(maxfloat), overflowthresold] */
	if (ix<=0x42b2d4fc) {
	    w = Kotlin_math_expf((float)0.5*fabsf(x));
	    t = h*w;
	    return t*w;
	}

    /* |x| > overflowthresold, sinh(x) overflow */
	return x*shuge_sinhf;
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
 */

/* cosh(x)
 * Method :
 * mathematically cosh(x) if defined to be (exp(x)+exp(-x))/2
 *	1. Replace x by |x| (cosh(x) = cosh(-x)).
 *	2.
 *		                                        [ exp(x) - 1 ]^2
 *	    0        <= x <= ln2/2  :  cosh(x) := 1 + -------------------
 *			       			           2*exp(x)
 *
 *		                                  exp(x) +  1/exp(x)
 *	    ln2/2    <= x <= 22     :  cosh(x) := -------------------
 *			       			          2
 *	    22       <= x <= lnovft :  cosh(x) := exp(x)/2
 *	    lnovft   <= x <= ln2ovft:  cosh(x) := exp(x/2)/2 * exp(x/2)
 *	    ln2ovft  <  x	    :  cosh(x) := huge*huge (overflow)
 *
 * Special cases:
 *	cosh(x) is |x| if x is +INF, -INF, or NaN.
 *	only cosh(0)=1 is exact for finite x.
 */

static const double one_cosh = 1.0, half_cosh=0.5, huge_cosh = 1.0e300;

	double Kotlin_math_cosh(double x)
{
	double t,w;
	int ix;
	unsigned lx;

    /* High word of |x|. */
	ix = HIGH_WORD(x);
	ix &= 0x7fffffff;

    /* x is INF or NaN */
	if(ix>=0x7ff00000) return x*x;

    /* |x| in [0,0.5*ln2], return 1+expm1(|x|)^2/(2*exp(|x|)) */
	if(ix<0x3fd62e43) {
	    t = Kotlin_math_expm1(fabs(x));
	    w = one_cosh+t;
	    if (ix<0x3c800000) return w;	/* cosh(tiny) = 1 */
	    return one_cosh+(t*t)/(w+w);
	}

    /* |x| in [0.5*ln2,22], return (exp(|x|)+1/exp(|x|)/2; */
	if (ix < 0x40360000) {
		t = Kotlin_math_exp(fabs(x));
		return half_cosh*t+half_cosh/t;
	}

    /* |x| in [22, log(maxdouble)] return half*exp(|x|) */
	if (ix < 0x40862E42)  return half_cosh*Kotlin_math_exp(fabs(x));

    /* |x| in [log(maxdouble), overflowthresold] */
	lx = LOW_WORD(x);
	if (ix<0x408633CE ||
	      ((ix==0x408633ce)&&(lx<=(unsigned)0x8fb9f87d))) {
	    w = Kotlin_math_exp(half_cosh*fabs(x));
	    t = half_cosh*w;
	    return t*w;
	}

    /* |x| > overflowthresold, cosh(x) overflow */
	return huge_cosh*huge_cosh;
}

/* ef_cosh.c -- float version of e_cosh.c.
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

static const float one_coshf = 1.0, half_coshf=0.5;

	float Kotlin_math_coshf(float x)
{
	float t,w;
	int32_t ix;

	GET_FLOAT_WORD(ix,x);
	ix &= 0x7fffffff;

    /* x is INF or NaN */
	if((ix) >= 0x7f800000) return x*x;

    /* |x| in [0,0.5*ln2], return 1+expm1(|x|)^2/(2*exp(|x|)) */
	if(ix<0x3eb17218) {
	    t = Kotlin_math_expm1f(fabsf(x));
	    w = one_coshf+t;
	    if (ix<0x24000000) return w;	/* cosh(tiny) = 1 */
	    return one_coshf+(t*t)/(w+w);
	}

    /* |x| in [0.5*ln2,22], return (exp(|x|)+1/exp(|x|)/2; */
	if (ix < 0x41b00000) {
		t = Kotlin_math_expf(fabsf(x));
		return half_coshf*t+half_coshf/t;
	}

    /* |x| in [22, log(maxfloat)] return half*exp(|x|) */
	if (ix<0x42b17180)
	  return half_coshf*Kotlin_math_expf(fabsf(x));

    /* |x| in [log(maxfloat), overflowthresold] */
	if (ix <= 0x42b2d4fc) {
	    w = Kotlin_math_expf(half_coshf*fabsf(x));
	    t = half_coshf*w;
	    return t*w;
	}

    /* |x| > overflowthresold, cosh(x) overflow */
	return __math_oflowf(0);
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
 */

/* Tanh(x)
 * Return the Hyperbolic Tangent of x
 *
 * Method :
 *				       x    -x
 *				      e  - e
 *	0. tanh(x) is defined to be -----------
 *				       x    -x
 *				      e  + e
 *	1. reduce x to non-negative by tanh(-x) = -tanh(x).
 *	2.  0      <= x <= 2**-55 : tanh(x) := x*(one+x)
 *					        -t
 *	    2**-55 <  x <=  1     : tanh(x) := -----; t = expm1(-2x)
 *					       t + 2
 *						     2
 *	    1      <= x <=  22.0  : tanh(x) := 1-  ----- ; t=expm1(2x)
 *						   t + 2
 *	    22.0   <  x <= INF    : tanh(x) := 1.
 *
 * Special cases:
 *	tanh(NaN) is NaN;
 *	only tanh(0)=0 is exact for finite argument.
 */

static const double one_tanh=1.0, two_tanh=2.0, tiny_tanh = 1.0e-300;

	double Kotlin_math_tanh(double x)
{
	double t,z;
	int jx,ix;

    /* High word of |x|. */
	jx = HIGH_WORD(x);
	ix = jx&0x7fffffff;

    /* x is INF or NaN */
	if(ix>=0x7ff00000) {
	    if (jx>=0) return one_tanh/x+one_tanh;    /* tanh(+-inf)=+-1 */
	    else       return one_tanh/x-one_tanh;    /* tanh(NaN) = NaN */
	}

    /* |x| < 22 */
	if (ix < 0x40360000) {		/* |x|<22 */
	    if (ix<0x3c800000) 		/* |x|<2**-55 */
		return x*(one_tanh+x);    	/* tanh(small) = small */
	    if (ix>=0x3ff00000) {	/* |x|>=1  */
		t = Kotlin_math_expm1(two_tanh*fabs(x));
		z = one_tanh - two_tanh/(t+two_tanh);
	    } else {
	        t = Kotlin_math_expm1(-two_tanh*fabs(x));
	        z= -t/(t+two_tanh);
	    }
    /* |x| > 22, return +-1 */
	} else {
	    z = one_tanh - tiny_tanh;		/* raised inexact flag */
	}
	return (jx>=0)? z: -z;
}

/* sf_tanh.c -- float version of s_tanh.c.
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

static const float one_tanhf=1.0, two_tanhf=2.0, tiny_tanhf = 1.0e-30;

	float Kotlin_math_tanhf(float x)
{
	float t,z;
	int32_t jx,ix;

	GET_FLOAT_WORD(jx,x);
	ix = jx&0x7fffffff;

    /* x is INF or NaN */
	if((ix) >= 0x7f800000) {
	    if (jx>=0) return one_tanhf/x+one_tanhf;    /* tanh(+-inf)=+-1 */
	    else       return one_tanhf/x-one_tanhf;    /* tanh(NaN) = NaN */
	}

    /* |x| < 22 */
	if (ix < 0x41b00000) {		/* |x|<22 */
	    if (ix<0x24000000) 		/* |x|<2**-55 */
		return x*(one_tanhf+x);    	/* tanh(small) = small */
	    if (ix>=0x3f800000) {	/* |x|>=1  */
		t = Kotlin_math_expm1f(two_tanhf*fabsf(x));
		z = one_tanhf - two_tanhf/(t+two_tanhf);
	    } else {
	        t = Kotlin_math_expm1f(-two_tanhf*fabsf(x));
	        z= -t/(t+two_tanhf);
	    }
    /* |x| > 22, return +-1 */
	} else {
	    z = one_tanhf - tiny_tanhf;		/* raised inexact flag */
	}
	return (jx>=0)? z: -z;
}
