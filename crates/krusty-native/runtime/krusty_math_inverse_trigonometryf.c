#include "krusty_math.h"

/* The float `asin`, `acos`, `atan` and `atan2` from newlib 4.4.0: fdlibm's, converted by Ian Lance
 * Taylor, Cygnus Support. Modified: the names, the word access macros, and the argument from
 * which `atan` answers pi/2, which was found by comparing results with a libm in use. */

/* ef_asin.c -- float version of e_asin.c.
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
one_asinf =  1.0000000000e+00, /* 0x3F800000 */
huge_asinf =  1.000e+30,
pio2_hi_asinf = 1.57079637050628662109375f,
pio2_lo_asinf = -4.37113900018624283e-8f,
pio4_hi_asinf = 0.785398185253143310546875f,
	/* coefficient for R(x^2) */
pS0_asinf =  1.6666667163e-01, /* 0x3e2aaaab */
pS1_asinf = -3.2556581497e-01, /* 0xbea6b090 */
pS2_asinf =  2.0121252537e-01, /* 0x3e4e0aa8 */
pS3_asinf = -4.0055535734e-02, /* 0xbd241146 */
pS4_asinf =  7.9153501429e-04, /* 0x3a4f7f04 */
pS5_asinf =  3.4793309169e-05, /* 0x3811ef08 */
qS1_asinf = -2.4033949375e+00, /* 0xc019d139 */
qS2_asinf =  2.0209457874e+00, /* 0x4001572d */
qS3_asinf = -6.8828397989e-01, /* 0xbf303361 */
qS4_asinf =  7.7038154006e-02; /* 0x3d9dc62e */

	float Kotlin_math_asinf(float x)
{
	float t,w,p,q,c,r,s;
	int32_t hx,ix;
	GET_FLOAT_WORD(hx,x);
	ix = hx&0x7fffffff;
	if(ix==0x3f800000) {
		/* asin(1)=+-pi/2 with inexact */
	    return x*pio2_hi_asinf+x*pio2_lo_asinf;
	} else if(ix> 0x3f800000) {	/* |x|>= 1 */
	    return (x-x)/(x-x);		/* asin(|x|>1) is NaN */
	} else if (ix<0x3f000000) {	/* |x|<0.5 */
	    if(ix<0x32000000) {		/* if |x| < 2**-27 */
		if(huge_asinf+x>one_asinf) return x;/* return x with inexact if x!=0*/
          } else {
		t = x*x;
		p = t*(pS0_asinf+t*(pS1_asinf+t*(pS2_asinf+t*(pS3_asinf+t*(pS4_asinf+t*pS5_asinf)))));
		q = one_asinf+t*(qS1_asinf+t*(qS2_asinf+t*(qS3_asinf+t*qS4_asinf)));
		w = p/q;
		return x+x*w;
          }
	}
	/* 1> |x|>= 0.5 */
	w = one_asinf-fabsf(x);
	t = w*(float)0.5;
	p = t*(pS0_asinf+t*(pS1_asinf+t*(pS2_asinf+t*(pS3_asinf+t*(pS4_asinf+t*pS5_asinf)))));
	q = one_asinf+t*(qS1_asinf+t*(qS2_asinf+t*(qS3_asinf+t*qS4_asinf)));
	s = __builtin_sqrtf(t);
	if(ix>=0x3F79999A) { 	/* if |x| > 0.975 */
	    w = p/q;
	    t = pio2_hi_asinf-((float)2.0*(s+s*w)-pio2_lo_asinf);
	} else {
	    int32_t iw;
	    w  = s;
	    GET_FLOAT_WORD(iw,w);
	    SET_FLOAT_WORD(w,iw&0xfffff000);
	    c  = (t-w*w)/(s+w);
	    r  = p/q;
	    p  = (float)2.0*s*r-(pio2_lo_asinf-(float)2.0*c);
	    q  = pio4_hi_asinf-(float)2.0*w;
	    t  = pio4_hi_asinf-(p-q);
	}
	if(hx>0) return t; else return -t;
}

/* ef_acos.c -- float version of e_acos.c.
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
one_acosf =  1.0000000000e+00, /* 0x3F800000 */
pi_acosf =  3.1415925026e+00, /* 0x40490fda */
pio2_hi_acosf =  1.5707962513e+00, /* 0x3fc90fda */
pio2_lo_acosf =  7.5497894159e-08, /* 0x33a22168 */
pS0_acosf =  1.6666667163e-01, /* 0x3e2aaaab */
pS1_acosf = -3.2556581497e-01, /* 0xbea6b090 */
pS2_acosf =  2.0121252537e-01, /* 0x3e4e0aa8 */
pS3_acosf = -4.0055535734e-02, /* 0xbd241146 */
pS4_acosf =  7.9153501429e-04, /* 0x3a4f7f04 */
pS5_acosf =  3.4793309169e-05, /* 0x3811ef08 */
qS1_acosf = -2.4033949375e+00, /* 0xc019d139 */
qS2_acosf =  2.0209457874e+00, /* 0x4001572d */
qS3_acosf = -6.8828397989e-01, /* 0xbf303361 */
qS4_acosf =  7.7038154006e-02; /* 0x3d9dc62e */

	float Kotlin_math_acosf(float x)
{
	float z,p,q,r,w,s,c,df;
	int32_t hx,ix;
	GET_FLOAT_WORD(hx,x);
	ix = hx&0x7fffffff;
	if(ix==0x3f800000) {		/* |x|==1 */
	    if(hx>0) return 0.0;	/* acos(1) = 0  */
	    else return pi_acosf+(float)2.0*pio2_lo_acosf;	/* acos(-1)= pi */
	} else if(ix>0x3f800000) {	/* |x| >= 1 */
	    return (x-x)/(x-x);		/* acos(|x|>1) is NaN */
	}
	if(ix<0x3f000000) {	/* |x| < 0.5 */
	    if(ix<=0x23000000) return pio2_hi_acosf+pio2_lo_acosf;/*if|x|<2**-57*/
	    z = x*x;
	    p = z*(pS0_acosf+z*(pS1_acosf+z*(pS2_acosf+z*(pS3_acosf+z*(pS4_acosf+z*pS5_acosf)))));
	    q = one_acosf+z*(qS1_acosf+z*(qS2_acosf+z*(qS3_acosf+z*qS4_acosf)));
	    r = p/q;
	    return pio2_hi_acosf - (x - (pio2_lo_acosf-x*r));
	} else  if (hx<0) {		/* x < -0.5 */
	    z = (one_acosf+x)*(float)0.5;
	    p = z*(pS0_acosf+z*(pS1_acosf+z*(pS2_acosf+z*(pS3_acosf+z*(pS4_acosf+z*pS5_acosf)))));
	    q = one_acosf+z*(qS1_acosf+z*(qS2_acosf+z*(qS3_acosf+z*qS4_acosf)));
	    s = __builtin_sqrtf(z);
	    r = p/q;
	    w = r*s-pio2_lo_acosf;
	    return pi_acosf - (float)2.0*(s+w);
	} else {			/* x > 0.5 */
	    int32_t idf;
	    z = (one_acosf-x)*(float)0.5;
	    s = __builtin_sqrtf(z);
	    df = s;
	    GET_FLOAT_WORD(idf,df);
	    SET_FLOAT_WORD(df,idf&0xfffff000);
	    c  = (z-df*df)/(s+df);
	    p = z*(pS0_acosf+z*(pS1_acosf+z*(pS2_acosf+z*(pS3_acosf+z*(pS4_acosf+z*pS5_acosf)))));
	    q = one_acosf+z*(qS1_acosf+z*(qS2_acosf+z*(qS3_acosf+z*qS4_acosf)));
	    r = p/q;
	    w = r*s+c;
	    return (float)2.0*(df+w);
	}
}

/* sf_atan.c -- float version of s_atan.c.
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

static const float atanhi_atanf[] = {
  4.6364760399e-01, /* atan(0.5)hi 0x3eed6338 */
  7.8539812565e-01, /* atan(1.0)hi 0x3f490fda */
  9.8279368877e-01, /* atan(1.5)hi 0x3f7b985e */
  1.5707962513e+00, /* atan(inf)hi 0x3fc90fda */
};

static const float atanlo_atanf[] = {
  5.0121582440e-09, /* atan(0.5)lo 0x31ac3769 */
  3.7748947079e-08, /* atan(1.0)lo 0x33222168 */
  3.4473217170e-08, /* atan(1.5)lo 0x33140fb4 */
  7.5497894159e-08, /* atan(inf)lo 0x33a22168 */
};

static const float aT_atanf[] = {
  3.3333334327e-01, /* 0x3eaaaaaa */
 -2.0000000298e-01, /* 0xbe4ccccd */
  1.4285714924e-01, /* 0x3e124925 */
 -1.1111110449e-01, /* 0xbde38e38 */
  9.0908870101e-02, /* 0x3dba2e6e */
 -7.6918758452e-02, /* 0xbd9d8795 */
  6.6610731184e-02, /* 0x3d886b35 */
 -5.8335702866e-02, /* 0xbd6ef16b */
  4.9768779427e-02, /* 0x3d4bda59 */
 -3.6531571299e-02, /* 0xbd15a221 */
  1.6285819933e-02, /* 0x3c8569d7 */
};

	static const float
one_atanf   = 1.0,
huge_atanf   = 1.0e30;

	float Kotlin_math_atanf(float x)
{
	float w,s1,s2,z;
	int32_t ix,hx,id;

	GET_FLOAT_WORD(hx,x);
	ix = hx&0x7fffffff;
	if(ix>=0x4c000000) {	/* if |x| >= 2^25 */
	    if((ix) > 0x7f800000)
		return x+x;		/* NaN */
	    if(hx>0) return  atanhi_atanf[3]+atanlo_atanf[3];
	    else     return -atanhi_atanf[3]-atanlo_atanf[3];
	} if (ix < 0x3ee00000) {	/* |x| < 0.4375 */
	    if (ix < 0x31000000) {	/* |x| < 2^-29 */
		if(huge_atanf+x>one_atanf) return x;	/* raise inexact */
	    }
	    id = -1;
	} else {
	x = fabsf(x);
	if (ix < 0x3f980000) {		/* |x| < 1.1875 */
	    if (ix < 0x3f300000) {	/* 7/16 <=|x|<11/16 */
		id = 0; x = ((float)2.0*x-one_atanf)/((float)2.0+x);
	    } else {			/* 11/16<=|x|< 19/16 */
		id = 1; x  = (x-one_atanf)/(x+one_atanf);
	    }
	} else {
	    if (ix < 0x401c0000) {	/* |x| < 2.4375 */
		id = 2; x  = (x-(float)1.5)/(one_atanf+(float)1.5*x);
	    } else {			/* 2.4375 <= |x| < 2^66 */
		id = 3; x  = -(float)1.0/x;
	    }
	}}
    /* end of argument reduction */
	z = x*x;
	w = z*z;
    /* break sum from i=0 to 10 aT[i]z**(i+1) into odd and even poly */
	s1 = z*(aT_atanf[0]+w*(aT_atanf[2]+w*(aT_atanf[4]+w*(aT_atanf[6]+w*(aT_atanf[8]+w*aT_atanf[10])))));
	s2 = w*(aT_atanf[1]+w*(aT_atanf[3]+w*(aT_atanf[5]+w*(aT_atanf[7]+w*aT_atanf[9]))));
	if (id<0) return x - x*(s1+s2);
	else {
	    z = atanhi_atanf[id] - ((x*(s1+s2) - atanlo_atanf[id]) - x);
	    return (hx<0)? -z:z;
	}
}

/* ef_atan2.c -- float version of e_atan2.c.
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
tiny_atan2f  = 1.0e-30,
zero_atan2f  = 0.0,
pi_o_4_atan2f  = 7.8539818525e-01, /* 0x3f490fdb */
pi_o_2_atan2f  = 1.5707963705e+00, /* 0x3fc90fdb */
pi_atan2f      = 3.1415927410e+00,  /* 0x40490fdb */
pi_lo_atan2f   = -8.7422776573e-08; /* 0xb3bbbd2e */

	float Kotlin_math_atan2f(float y, float x)
{
	float z;
	int32_t k,m,hx,hy,ix,iy;

	GET_FLOAT_WORD(hx,x);
	ix = hx&0x7fffffff;
	GET_FLOAT_WORD(hy,y);
	iy = hy&0x7fffffff;
	if((ix) > 0x7f800000||
	   (iy) > 0x7f800000)	/* x or y is NaN */
	   return x+y;
	if(hx==0x3f800000) return Kotlin_math_atanf(y);   /* x=1.0 */
	m = ((hy>>31)&1)|((hx>>30)&2);	/* 2*sign(x)+sign(y) */

    /* when y = 0 */
	if((iy) == 0) {
	    switch(m) {
		case 0:
		case 1: return y; 	/* atan(+-0,+anything)=+-0 */
		case 2: return  pi_atan2f+tiny_atan2f;/* atan(+0,-anything) = pi */
		case 3: return -pi_atan2f-tiny_atan2f;/* atan(-0,-anything) =-pi */
	    }
	}
    /* when x = 0 */
	if((ix) == 0) return (hy<0)?  -pi_o_2_atan2f-tiny_atan2f: pi_o_2_atan2f+tiny_atan2f;

    /* when x is INF */
	if((ix) == 0x7f800000) {
	    if((iy) == 0x7f800000) {
		switch(m) {
		    case 0: return  pi_o_4_atan2f+tiny_atan2f;/* atan(+INF,+INF) */
		    case 1: return -pi_o_4_atan2f-tiny_atan2f;/* atan(-INF,+INF) */
		    case 2: return  (float)3.0*pi_o_4_atan2f+tiny_atan2f;/*atan(+INF,-INF)*/
		    case 3: return (float)-3.0*pi_o_4_atan2f-tiny_atan2f;/*atan(-INF,-INF)*/
		}
	    } else {
		switch(m) {
		    case 0: return  zero_atan2f  ;	/* atan(+...,+INF) */
		    case 1: return -zero_atan2f  ;	/* atan(-...,+INF) */
		    case 2: return  pi_atan2f+tiny_atan2f  ;	/* atan(+...,-INF) */
		    case 3: return -pi_atan2f-tiny_atan2f  ;	/* atan(-...,-INF) */
		}
	    }
	}
    /* when y is INF */
	if((iy) == 0x7f800000) return (hy<0)? -pi_o_2_atan2f-tiny_atan2f: pi_o_2_atan2f+tiny_atan2f;

    /* compute y/x */
	k = (iy-ix)>>23;
	if(k > 60) z=pi_o_2_atan2f+(float)0.5*pi_lo_atan2f; 	/* |y/x| >  2**60 */
	else if(hx<0&&k<-60) z=0.0; 	/* |y|/x < -2**60 */
	else z=Kotlin_math_atanf(fabsf(y/x));	/* safe to do y/x */
	switch (m) {
	    case 0: return       z  ;	/* atan(+,+) */
	    case 1: {
	    	      uint32_t zh;
		      GET_FLOAT_WORD(zh,z);
		      SET_FLOAT_WORD(z,zh ^ 0x80000000);
		    }
		    return       z  ;	/* atan(-,+) */
	    case 2: return  pi_atan2f-(z-pi_lo_atan2f);/* atan(+,-) */
	    default: /* case 3 */
	    	    return  (z-pi_lo_atan2f)-pi_atan2f;/* atan(-,-) */
	}
}
