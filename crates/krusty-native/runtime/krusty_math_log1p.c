#include "krusty_math.h"

/* `log1p` (Kotlin's `ln1p`) from fdlibm (https://www.netlib.org/fdlibm) and its float version from
 * newlib 4.4.0 (converted by Ian Lance Taylor, Cygnus Support). Modified: the names, the word
 * access macros, and the order in which the `double` version adds up its polynomial. Results depend
 * on that order in the last bit; this one was chosen by comparing the results of every order with a
 * libm in use. */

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

/* double log1p(double x)
 *
 * Method :
 *   1. Argument Reduction: find k and f such that
 *			1+x = 2^k * (1+f),
 *	   where  sqrt(2)/2 < 1+f < sqrt(2) .
 *
 *      Note. If k=0, then f=x is exact. However, if k!=0, then f
 *	may not be representable exactly. In that case, a correction
 *	term is need. Let u=1+x rounded. Let c = (1+x)-u, then
 *	log(1+x) - log(u) ~ c/u. Thus, we proceed to compute log(u),
 *	and add back the correction term c/u.
 *	(Note: when x > 2**53, one can simply return log(x))
 *
 *   2. Approximation of log1p(f).
 *	Let s = f/(2+f) ; based on log(1+f) = log(1+s) - log(1-s)
 *		 = 2s + 2/3 s**3 + 2/5 s**5 + .....,
 *	     	 = 2s + s*R
 *      We use a special Reme algorithm on [0,0.1716] to generate
 * 	a polynomial of degree 14 to approximate R The maximum error
 *	of this polynomial approximation is bounded by 2**-58.45. In
 *	other words,
 *		        2      4      6      8      10      12      14
 *	    R(z) ~ Lp1*s +Lp2*s +Lp3*s +Lp4*s +Lp5*s  +Lp6*s  +Lp7*s
 *  	(the values of Lp1 to Lp7 are listed in the program)
 *	and
 *	    |      2          14          |     -58.45
 *	    | Lp1*s +...+Lp7*s    -  R(z) | <= 2
 *	    |                             |
 *	Note that 2s = f - s*f = f - hfsq + s*hfsq, where hfsq = f*f/2.
 *	In order to guarantee error in log below 1ulp, we compute log
 *	by
 *		log1p(f) = f - (hfsq - s*(hfsq+R)).
 *
 *	3. Finally, log1p(x) = k*ln2 + log1p(f).
 *		 	     = k*ln2_hi+(f-(hfsq-(s*(hfsq+R)+k*ln2_lo)))
 *	   Here ln2 is split into two floating point number:
 *			ln2_hi + ln2_lo,
 *	   where n*ln2_hi is always exact for |n| < 2000.
 *
 * Special cases:
 *	log1p(x) is NaN with signal if x < -1 (including -INF) ;
 *	log1p(+INF) is +INF; log1p(-1) is -INF with signal;
 *	log1p(NaN) is that NaN with no signal.
 *
 * Accuracy:
 *	according to an error analysis, the error is always less than
 *	1 ulp (unit in the last place).
 *
 * Constants:
 * The hexadecimal values are the intended ones for the following
 * constants. The decimal values may be used, provided that the
 * compiler will convert from decimal to binary accurately enough
 * to produce the hexadecimal values shown.
 *
 * Note: Assuming log() return accurate answer, the following
 * 	 algorithm can be used to compute log1p(x) to within a few ULP:
 *
 *		u = 1+x;
 *		if(u==1.0) return x ; else
 *			   return log(u)*(x/(u-1.0));
 *
 *	 See HP-15C Advanced Functions Handbook, p.193.
 */

static const double
ln2_hi_log1p  =  6.93147180369123816490e-01,	/* 3fe62e42 fee00000 */
ln2_lo_log1p  =  1.90821492927058770002e-10,	/* 3dea39ef 35793c76 */
two54_log1p   =  1.80143985094819840000e+16,  /* 43500000 00000000 */
Lp1_log1p = 6.666666666666735130e-01,  /* 3FE55555 55555593 */
Lp2_log1p = 3.999999999940941908e-01,  /* 3FD99999 9997FA04 */
Lp3_log1p = 2.857142874366239149e-01,  /* 3FD24924 94229359 */
Lp4_log1p = 2.222219843214978396e-01,  /* 3FCC71C5 1D8E78AF */
Lp5_log1p = 1.818357216161805012e-01,  /* 3FC74664 96CB03DE */
Lp6_log1p = 1.531383769920937332e-01,  /* 3FC39A09 D078C69F */
Lp7_log1p = 1.479819860511658591e-01;  /* 3FC2F112 DF3E5244 */

static double zero_log1p = 0.0;

	double Kotlin_math_ln1p(double x)
{
	double hfsq,f,c,s,z,z2,z4,R,u;
	int k,hx,hu,ax;

	hx = HIGH_WORD(x);		/* high word of x */
	ax = hx&0x7fffffff;

	k = 1;
	if (hx < 0x3FDA827A) {			/* x < 0.41422  */
	    if(ax>=0x3ff00000) {		/* x <= -1.0 */
		if(x==-1.0) return -two54_log1p/zero_log1p; /* log1p(-1)=+inf */
		else return (x-x)/(x-x);	/* log1p(x<-1)=NaN */
	    }
	    if(ax<0x3e200000) {			/* |x| < 2**-29 */
		if(two54_log1p+x>zero_log1p			/* raise inexact */
	            &&ax<0x3c900000) 		/* |x| < 2**-54 */
		    return x;
		else
		    return x - x*x*0.5;
	    }
	    if(hx>0||hx<=((int)0xbfd2bec3)) {
		k=0;f=x;hu=1;}	/* -0.2929<x<0.41422 */
	}
	if (hx >= 0x7ff00000) return x+x;
	if(k!=0) {
	    if(hx<0x43400000) {
		u  = 1.0+x;
	        hu = HIGH_WORD(u);		/* high word of u */
	        k  = (hu>>20)-1023;
	        c  = (k>0)? 1.0-(u-x):x-(u-1.0);/* correction term */
		c /= u;
	    } else {
		u  = x;
	        hu = HIGH_WORD(u);		/* high word of u */
	        k  = (hu>>20)-1023;
		c  = 0;
	    }
	    hu &= 0x000fffff;
	    if(hu<0x6a09e) {
	        SET_HIGH_WORD(u, hu|0x3ff00000);	/* normalize u */
	    } else {
	        k += 1;
	        SET_HIGH_WORD(u, hu|0x3fe00000);	/* normalize u/2 */
	        hu = (0x00100000-hu)>>2;
	    }
	    f = u-1.0;
	}
	hfsq=0.5*f*f;
	if(hu==0) {	/* |f| < 2**-20 */
	    if(f==zero_log1p) {
	        if(k==0) return zero_log1p;
	        else {c += k*ln2_lo_log1p; return k*ln2_hi_log1p+c;}
	    }
	    R = hfsq*(1.0-0.66666666666666666*f);
	    if(k==0) return f-R; else
	    	     return k*ln2_hi_log1p-((R-(k*ln2_lo_log1p+c))-f);
	}
 	s = f/(2.0+f);
	z = s*s;
	z2 = z*z;
	z4 = z2*z2;
	R = z*Lp1_log1p;
	R = R+z2*(Lp2_log1p+z*Lp3_log1p);
	R = R+z4*(Lp4_log1p+z*Lp5_log1p);
	R = R+z4*z2*(Lp6_log1p+z*Lp7_log1p);
	if(k==0) return f-(hfsq-s*(hfsq+R)); else
		 return k*ln2_hi_log1p-((hfsq-(s*(hfsq+R)+(k*ln2_lo_log1p+c)))-f);
}

/* sf_log1p.c -- float version of s_log1p.c.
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
ln2_hi_log1pf =   6.9313812256e-01,	/* 0x3f317180 */
ln2_lo_log1pf =   9.0580006145e-06,	/* 0x3717f7d1 */
two25_log1pf =    3.355443200e+07,	/* 0x4c000000 */
Lp1_log1pf = 6.6666668653e-01,	/* 3F2AAAAB */
Lp2_log1pf = 4.0000000596e-01,	/* 3ECCCCCD */
Lp3_log1pf = 2.8571429849e-01, /* 3E924925 */
Lp4_log1pf = 2.2222198546e-01, /* 3E638E29 */
Lp5_log1pf = 1.8183572590e-01, /* 3E3A3325 */
Lp6_log1pf = 1.5313838422e-01, /* 3E1CD04F */
Lp7_log1pf = 1.4798198640e-01; /* 3E178897 */

static const float zero_log1pf = 0.0;

	float Kotlin_math_ln1pf(float x)
{
	float hfsq,f,c,s,z,R,u;
	int32_t k,hx,hu,ax;

	GET_FLOAT_WORD(hx,x);
	ax = hx&0x7fffffff;

	k = 1;
	if ((hx) >= 0x7f800000) return x+x;
	if (hx < 0x3ed413d7) {			/* x < 0.41422  */
	    if(ax>=0x3f800000) {		/* x <= -1.0 */
		if(x==(float)-1.0)
		    return __math_divzerof (1); /* log1p(-1)=-inf */
		else
		    return __math_invalidf (x);	/* log1p(x<-1)=NaN */
	    }
	    if(ax<0x31000000) {			/* |x| < 2**-29 */
		if(two25_log1pf+x>zero_log1pf			/* raise inexact */
	            &&ax<0x24800000) 		/* |x| < 2**-54 */
		    return x;
		else
		    return x - x*x*(float)0.5;
	    }
	    if(hx>0||hx<=((int32_t)0xbe95f61f)) {
		k=0;f=x;hu=1;}	/* -0.2929<x<0.41422 */
	}
	if(k!=0) {
	    if(hx<0x5a000000) {
		u  = (float)1.0+x;
		GET_FLOAT_WORD(hu,u);
	        k  = (hu>>23)-127;
		/* correction term */
	        c  = (k>0)? (float)1.0-(u-x):x-(u-(float)1.0);
		c /= u;
	    } else {
		u  = x;
		GET_FLOAT_WORD(hu,u);
	        k  = (hu>>23)-127;
		c  = 0;
	    }
	    hu &= 0x007fffff;
	    if(hu<0x3504f7) {
	        SET_FLOAT_WORD(u,hu|0x3f800000);/* normalize u */
	    } else {
	        k += 1;
		SET_FLOAT_WORD(u,hu|0x3f000000);	/* normalize u/2 */
	        hu = (0x00800000-hu)>>2;
	    }
	    f = u-(float)1.0;
	}
	hfsq=(float)0.5*f*f;
	if(hu==0) {	/* |f| < 2**-20 */
           if(f==zero_log1pf) { if(k==0) return zero_log1pf;
                       else {c += k*ln2_lo_log1pf; return k*ln2_hi_log1pf+c;}}
	    R = hfsq*((float)1.0-(float)0.66666666666666666*f);
	    if(k==0) return f-R; else
	    	     return k*ln2_hi_log1pf-((R-(k*ln2_lo_log1pf+c))-f);
	}
 	s = f/((float)2.0+f);
	z = s*s;
	R = z*(Lp1_log1pf+z*(Lp2_log1pf+z*(Lp3_log1pf+z*(Lp4_log1pf+z*(Lp5_log1pf+z*(Lp6_log1pf+z*Lp7_log1pf))))));
	if(k==0) return f-(hfsq-s*(hfsq+R)); else
		 return k*ln2_hi_log1pf-((hfsq-(s*(hfsq+R)+(k*ln2_lo_log1pf+c)))-f);
}
