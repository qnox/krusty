#include "krusty_math.h"

/* `expm1` from fdlibm (https://www.netlib.org/fdlibm) and its float version from newlib 4.4.0
 * (converted by Ian Lance Taylor, Cygnus Support). Modified: the names, the word access macros, and
 * the order in which the `double` version adds up its polynomial. Results depend on that order in
 * the last bit; this one was chosen by comparing the results of every order with a libm in use. */

/*
 * ====================================================
 * Copyright (C) 2004 by Sun Microsystems, Inc. All rights reserved.
 *
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 */

/* expm1(x)
 * Returns exp(x)-1, the exponential of x minus 1.
 *
 * Method
 *   1. Argument reduction:
 *	Given x, find r and integer k such that
 *
 *               x = k*ln2 + r,  |r| <= 0.5*ln2 ~ 0.34658
 *
 *      Here a correction term c will be computed to compensate
 *	the error in r when rounded to a floating-point number.
 *
 *   2. Approximating expm1(r) by a special rational function on
 *	the interval [0,0.34658]:
 *	Since
 *	    r*(exp(r)+1)/(exp(r)-1) = 2+ r^2/6 - r^4/360 + ...
 *	we define R1(r*r) by
 *	    r*(exp(r)+1)/(exp(r)-1) = 2+ r^2/6 * R1(r*r)
 *	That is,
 *	    R1(r**2) = 6/r *((exp(r)+1)/(exp(r)-1) - 2/r)
 *		     = 6/r * ( 1 + 2.0*(1/(exp(r)-1) - 1/r))
 *		     = 1 - r^2/60 + r^4/2520 - r^6/100800 + ...
 *      We use a special Remes algorithm on [0,0.347] to generate
 * 	a polynomial of degree 5 in r*r to approximate R1. The
 *	maximum error of this polynomial approximation is bounded
 *	by 2**-61. In other words,
 *	    R1(z) ~ 1.0 + Q1*z + Q2*z**2 + Q3*z**3 + Q4*z**4 + Q5*z**5
 *	where 	Q1  =  -1.6666666666666567384E-2,
 * 		Q2  =   3.9682539681370365873E-4,
 * 		Q3  =  -9.9206344733435987357E-6,
 * 		Q4  =   2.5051361420808517002E-7,
 * 		Q5  =  -6.2843505682382617102E-9;
 *  	(where z=r*r, and the values of Q1 to Q5 are listed below)
 *	with error bounded by
 *	    |                  5           |     -61
 *	    | 1.0+Q1*z+...+Q5*z   -  R1(z) | <= 2
 *	    |                              |
 *
 *	expm1(r) = exp(r)-1 is then computed by the following
 * 	specific way which minimize the accumulation rounding error:
 *			       2     3
 *			      r     r    [ 3 - (R1 + R1*r/2)  ]
 *	      expm1(r) = r + --- + --- * [--------------------]
 *		              2     2    [ 6 - r*(3 - R1*r/2) ]
 *
 *	To compensate the error in the argument reduction, we use
 *		expm1(r+c) = expm1(r) + c + expm1(r)*c
 *			   ~ expm1(r) + c + r*c
 *	Thus c+r*c will be added in as the correction terms for
 *	expm1(r+c). Now rearrange the term to avoid optimization
 * 	screw up:
 *		        (      2                                    2 )
 *		        ({  ( r    [ R1 -  (3 - R1*r/2) ]  )  }    r  )
 *	 expm1(r+c)~r - ({r*(--- * [--------------------]-c)-c} - --- )
 *	                ({  ( 2    [ 6 - r*(3 - R1*r/2) ]  )  }    2  )
 *                      (                                             )
 *
 *		   = r - E
 *   3. Scale back to obtain expm1(x):
 *	From step 1, we have
 *	   expm1(x) = either 2^k*[expm1(r)+1] - 1
 *		    = or     2^k*[expm1(r) + (1-2^-k)]
 *   4. Implementation notes:
 *	(A). To save one multiplication, we scale the coefficient Qi
 *	     to Qi*2^i, and replace z by (x^2)/2.
 *	(B). To achieve maximum accuracy, we compute expm1(x) by
 *	  (i)   if x < -56*ln2, return -1.0, (raise inexact if x!=inf)
 *	  (ii)  if k=0, return r-E
 *	  (iii) if k=-1, return 0.5*(r-E)-0.5
 *        (iv)	if k=1 if r < -0.25, return 2*((r+0.5)- E)
 *	       	       else	     return  1.0+2.0*(r-E);
 *	  (v)   if (k<-2||k>56) return 2^k(1-(E-r)) - 1 (or exp(x)-1)
 *	  (vi)  if k <= 20, return 2^k((1-2^-k)-(E-r)), else
 *	  (vii) return 2^k(1-((E+2^-k)-r))
 *
 * Special cases:
 *	expm1(INF) is INF, expm1(NaN) is NaN;
 *	expm1(-INF) is -1, and
 *	for finite argument, only expm1(0)=0 is exact.
 *
 * Accuracy:
 *	according to an error analysis, the error is always less than
 *	1 ulp (unit in the last place).
 *
 * Misc. info.
 *	For IEEE double
 *	    if x >  7.09782712893383973096e+02 then expm1(x) overflow
 *
 * Constants:
 * The hexadecimal values are the intended ones for the following
 * constants. The decimal values may be used, provided that the
 * compiler will convert from decimal to binary accurately enough
 * to produce the hexadecimal values shown.
 */

static const double
one_expm1		= 1.0,
huge_expm1		= 1.0e+300,
tiny_expm1		= 1.0e-300,
o_threshold_expm1	= 7.09782712893383973096e+02,/* 0x40862E42, 0xFEFA39EF */
ln2_hi_expm1		= 6.93147180369123816490e-01,/* 0x3fe62e42, 0xfee00000 */
ln2_lo_expm1		= 1.90821492927058770002e-10,/* 0x3dea39ef, 0x35793c76 */
invln2_expm1		= 1.44269504088896338700e+00,/* 0x3ff71547, 0x652b82fe */
	/* scaled coefficients related to expm1 */
Q1_expm1  =  -3.33333333333331316428e-02, /* BFA11111 111110F4 */
Q2_expm1  =   1.58730158725481460165e-03, /* 3F5A01A0 19FE5585 */
Q3_expm1  =  -7.93650757867487942473e-05, /* BF14CE19 9EAADBB7 */
Q4_expm1  =   4.00821782732936239552e-06, /* 3ED0CFCA 86E65239 */
Q5_expm1  =  -2.01099218183624371326e-07; /* BE8AFDB7 6E09C32D */

	double Kotlin_math_expm1(double x)
{
	double y,hi,lo,c,t,e,hxs,hfx,r1,z2;
	int k,xsb;
	unsigned hx;

	hx  = HIGH_WORD(x);	/* high word of x */
	xsb = hx&0x80000000;		/* sign bit of x */
	if(xsb==0) y=x; else y= -x;	/* y = |x| */
	hx &= 0x7fffffff;		/* high word of |x| */

    /* filter out huge and non-finite argument */
	if(hx >= 0x4043687A) {			/* if |x|>=56*ln2 */
	    if(hx >= 0x40862E42) {		/* if |x|>=709.78... */
                if(hx>=0x7ff00000) {
		    if(((hx&0xfffff)|LOW_WORD(x))!=0)
		         return x+x; 	 /* NaN */
		    else return (xsb==0)? x:-1.0;/* exp(+-inf)={inf,-1} */
	        }
	        if(x > o_threshold_expm1) return huge_expm1*huge_expm1; /* overflow */
	    }
	    if(xsb!=0) { /* x < -56*ln2, return -1.0 with inexact */
		if(x+tiny_expm1<0.0)		/* raise inexact */
		return tiny_expm1-one_expm1;	/* return -1 */
	    }
	}

    /* argument reduction */
	if(hx > 0x3fd62e42) {		/* if  |x| > 0.5 ln2 */
	    if(hx < 0x3FF0A2B2) {	/* and |x| < 1.5 ln2 */
		if(xsb==0)
		    {hi = x - ln2_hi_expm1; lo =  ln2_lo_expm1;  k =  1;}
		else
		    {hi = x + ln2_hi_expm1; lo = -ln2_lo_expm1;  k = -1;}
	    } else {
		k  = invln2_expm1*x+((xsb==0)?0.5:-0.5);
		t  = k;
		hi = x - t*ln2_hi_expm1;	/* t*ln2_hi is exact here */
		lo = t*ln2_lo_expm1;
	    }
	    x  = hi - lo;
	    c  = (hi-x)-lo;
	}
	else if(hx < 0x3c900000) {  	/* when |x|<2**-54, return x */
	    t = huge_expm1+x;	/* return x with inexact flags when x!=0 */
	    return x - (t-(huge_expm1+x));
	}
	else k = 0;

    /* x is now in primary range */
	hfx = 0.5*x;
	hxs = x*hfx;
	z2 = hxs*hxs;
	r1 = one_expm1+hxs*Q1_expm1;
	r1 = r1+z2*(Q2_expm1+hxs*Q3_expm1);
	r1 = r1+z2*z2*(Q4_expm1+hxs*Q5_expm1);
	t  = 3.0-r1*hfx;
	e  = hxs*((r1-t)/(6.0 - x*t));
	if(k==0) return x - (x*e-hxs);		/* c is 0 */
	else {
	    e  = (x*(e-c)-c);
	    e -= hxs;
	    if(k== -1) return 0.5*(x-e)-0.5;
	    if(k==1) {
	       	if(x < -0.25) return -2.0*(e-(x+0.5));
	       	else 	      return  one_expm1+2.0*(x-e);
	    }
	    if (k <= -2 || k>56) {   /* suffice to return exp(x)-1 */
	        y = one_expm1-(e-x);
	        ADD_EXPONENT(y, k);	/* add k to y's exponent */
	        return y-one_expm1;
	    }
	    t = one_expm1;
	    if(k<20) {
	       	SET_HIGH_WORD(t, 0x3ff00000 - (0x200000>>k));  /* t=1-2^-k */
	       	y = t-(e-x);
	       	ADD_EXPONENT(y, k);	/* add k to y's exponent */
	   } else {
	       	SET_HIGH_WORD(t, ((0x3ff-k)<<20));	/* 2^-k */
	       	y = x-(e+t);
	       	y += one_expm1;
	       	ADD_EXPONENT(y, k);	/* add k to y's exponent */
	    }
	}
	return y;
}

/* sf_expm1.c -- float version of s_expm1.c.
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
one_expm1f		= 1.0,
huge_expm1f		= 1.0e+30,
tiny_expm1f		= 1.0e-30,
ln2_hi_expm1f		= 6.9313812256e-01,/* 0x3f317180 */
ln2_lo_expm1f		= 9.0580006145e-06,/* 0x3717f7d1 */
invln2_expm1f		= 1.4426950216e+00,/* 0x3fb8aa3b */
	/* scaled coefficients related to expm1 */
Q1_expm1f  =  -3.3333335072e-02, /* 0xbd088889 */
Q2_expm1f  =   1.5873016091e-03, /* 0x3ad00d01 */
Q3_expm1f  =  -7.9365076090e-05, /* 0xb8a670cd */
Q4_expm1f  =   4.0082177293e-06, /* 0x36867e54 */
Q5_expm1f  =  -2.0109921195e-07; /* 0xb457edbb */

	float Kotlin_math_expm1f(float x)
{
	float y,hi,lo,c,t,e,hxs,hfx,r1;
	int32_t k,xsb;
	uint32_t hx;

	GET_FLOAT_WORD(hx,x);
	xsb = hx&0x80000000;		/* sign bit of x */
	if(xsb==0) y=x; else y= -x;	/* y = |x| */
	hx &= 0x7fffffff;		/* high word of |x| */

    /* filter out huge and non-finite argument */
	if(hx >= 0x4195b844) {			/* if |x|>=27*ln2 */
	    if((hx) > 0x7f800000)
	        return x+x;
	    if((hx) == 0x7f800000)
		return (xsb==0)? x:-1.0;/* exp(+-inf)={inf,-1} */
	    if(xsb == 0 && hx > 0x42b17217) /* if x>=o_threshold */
		return __math_oflowf (0); /* overflow */
	    if(xsb!=0) { /* x < -27*ln2, return -1.0 with inexact */
		if(x+tiny_expm1f<(float)0.0)	/* raise inexact */
		return tiny_expm1f-one_expm1f;	/* return -1 */
	    }
	}

    /* argument reduction */
	if(hx > 0x3eb17218) {		/* if  |x| > 0.5 ln2 */
	    if(hx < 0x3F851592) {	/* and |x| < 1.5 ln2 */
		if(xsb==0)
		    {hi = x - ln2_hi_expm1f; lo =  ln2_lo_expm1f;  k =  1;}
		else
		    {hi = x + ln2_hi_expm1f; lo = -ln2_lo_expm1f;  k = -1;}
	    } else {
		k  = invln2_expm1f*x+((xsb==0)?(float)0.5:(float)-0.5);
		t  = k;
		hi = x - t*ln2_hi_expm1f;	/* t*ln2_hi is exact here */
		lo = t*ln2_lo_expm1f;
	    }
	    x  = hi - lo;
	    c  = (hi-x)-lo;
	}
	else if(hx < 0x33000000) {  	/* when |x|<2**-25, return x */
	    t = huge_expm1f+x;	/* return x with inexact flags when x!=0 */
	    return x - (t-(huge_expm1f+x));
	}
	else k = 0;

    /* x is now in primary range */
	hfx = (float)0.5*x;
	hxs = x*hfx;
	r1 = one_expm1f+hxs*(Q1_expm1f+hxs*(Q2_expm1f+hxs*(Q3_expm1f+hxs*(Q4_expm1f+hxs*Q5_expm1f))));
	t  = (float)3.0-r1*hfx;
	e  = hxs*((r1-t)/((float)6.0 - x*t));
	if(k==0) return x - (x*e-hxs);		/* c is 0 */
	else {
	    e  = (x*(e-c)-c);
	    e -= hxs;
	    if(k== -1) return (float)0.5*(x-e)-(float)0.5;
           if(k==1) {
	       	if(x < (float)-0.25) return -(float)2.0*(e-(x+(float)0.5));
	       	else 	      return  one_expm1f+(float)2.0*(x-e);
           }
	    if (k <= -2 || k>56) {   /* suffice to return exp(x)-1 */
	        int32_t i;
	        y = one_expm1f-(e-x);
		GET_FLOAT_WORD(i,y);
		SET_FLOAT_WORD(y,i+(k<<23));	/* add k to y's exponent */
	        return y-one_expm1f;
	    }
	    t = one_expm1f;
	    if(k<23) {
	        int32_t i;
	        SET_FLOAT_WORD(t,0x3f800000 - (0x1000000>>k)); /* t=1-2^-k */
	       	y = t-(e-x);
		GET_FLOAT_WORD(i,y);
		SET_FLOAT_WORD(y,i+(k<<23));	/* add k to y's exponent */
	   } else {
	        int32_t i;
		SET_FLOAT_WORD(t,((0x7f-k)<<23));	/* 2^-k */
	       	y = x-(e+t);
	       	y += one_expm1f;
		GET_FLOAT_WORD(i,y);
		SET_FLOAT_WORD(y,i+(k<<23));	/* add k to y's exponent */
	    }
	}
	return y;
}
