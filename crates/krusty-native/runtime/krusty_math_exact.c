#include "krusty_math.h"

/* The functions of `kotlin.math` whose results are exact or correctly rounded by definition: `sqrt`,
 * `withSign`, `nextTowards` and `IEEErem`.
 *
 * `IEEErem` is fdlibm's `remainder`, as newlib 4.4.0 carries it (float version converted by Ian Lance
 * Taylor, Cygnus Support), over this runtime's `%`. Modified: the names and the word access macros. */

kt_double Kotlin_math_sqrt(kt_double x)
{
	return __builtin_sqrt(x);
}

kt_float Kotlin_math_sqrtf(kt_float x)
{
	return __builtin_sqrtf(x);
}

kt_double Kotlin_math_Double_withSign(kt_double x, kt_double sign)
{
	return __builtin_copysign(x, sign);
}

kt_float Kotlin_math_Float_withSign(kt_float x, kt_float sign)
{
	return __builtin_copysignf(x, sign);
}

/* The value next to `x` on the way to `to`; `to` itself when they are equal, so that zeros take the
 * sign of `to`. */
kt_double Kotlin_math_Double_nextTowards(kt_double x, kt_double to)
{
	if (x != x || to != to)
		return x + to;
	if (x == to)
		return to;
	return x < to ? kt_next_up_double(x) : kt_next_down_double(x);
}

kt_float Kotlin_math_Float_nextTowards(kt_float x, kt_float to)
{
	if (x != x || to != to)
		return x + to;
	if (x == to)
		return to;
	return x < to ? kt_next_up_float(x) : kt_next_down_float(x);
}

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

/* remainder(x,p)
 * Return :
 * 	returns  x REM p  =  x - [x/p]*p as if in infinite
 * 	precise arithmetic, where [x/p] is the (infinite bit)
 *	integer nearest x/p (in half way case choose the even one).
 * Method :
 *	Based on fmod() return x-[x/p]chopped*p exactlp.
 */

static const double zero_remainder = 0.0;

	double Kotlin_math_Double_IEEErem(double x, double p)
{
	int32_t hx,hp;
	uint32_t sx,lx,lp;
	double p_half;

	hx = HIGH_WORD(x); lx = LOW_WORD(x);
	hp = HIGH_WORD(p); lp = LOW_WORD(p);
	sx = hx&0x80000000;
	hp &= 0x7fffffff;
	hx &= 0x7fffffff;

    /* purge off exception values */
	if((hp|lp)==0) return (x*p)/(x*p); 	/* p = 0 */
	if((hx>=0x7ff00000)||			/* x not finite */
	  ((hp>=0x7ff00000)&&			/* p is NaN */
	  (((hp-0x7ff00000)|lp)!=0)))
	    return (x*p)/(x*p);

	if (hp<=0x7fdfffff) x = kt_rem_double(x,p+p);	/* now x < 2p */
	if (((hx-hp)|(lx-lp))==0) return zero_remainder*x;
	x  = __builtin_fabs(x);
	p  = __builtin_fabs(p);
	if (hp<0x00200000) {
	    if(x+x>p) {
		x-=p;
		if(x+x>=p) x -= p;
	    }
	} else {
	    p_half = 0.5*p;
	    if(x>p_half) {
		x-=p;
		if(x>=p_half) x -= p;
	    }
	}
	hx = HIGH_WORD(x);
	x = asdouble(asuint64(x) ^ (uint64_t)(uint32_t)sx << 32);
	return x;
}


/* ef_remainder.c -- float version of e_remainder.c.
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

static const float zero_remainderf = 0.0;

	float Kotlin_math_Float_IEEErem(float x, float p)
{
	int32_t hx,hp;
	uint32_t sx;
	float p_half;

	GET_FLOAT_WORD(hx,x);
	GET_FLOAT_WORD(hp,p);
	sx = hx&0x80000000;
	hp &= 0x7fffffff;
	hx &= 0x7fffffff;

    /* purge off exception values */
	if((hp) == 0||
	   (hx) >= 0x7f800000||
	   (hp) > 0x7f800000)
	    return (x*p)/(x*p);

	if (hp<=0x7effffff) x = kt_rem_float(x,p+p); /* now x < 2p */
	if ((hx-hp)==0) return zero_remainderf*x;
	x  = __builtin_fabsf(x);
	p  = __builtin_fabsf(p);
	if (hp<0x01000000) {
	    if(x+x>p) {
		x-=p;
		if(x+x>=p) x -= p;
	    }
	} else {
	    p_half = (float)0.5*p;
	    if(x>p_half) {
		x-=p;
		if(x>=p_half) x -= p;
	    }
	}
	GET_FLOAT_WORD(hx,x);
	SET_FLOAT_WORD(x,hx^sx);
	return x;
}
