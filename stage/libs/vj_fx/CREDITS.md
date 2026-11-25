# Credits

Each port in [the effects directory](../../resources/effects/) carries its
upstream author, licence and full notice in its own header.

- The `5xx_trans_*` files numbered 501–598 are ports from
  [gl-transitions](https://github.com/gl-transitions/gl-transitions).
  The files use the MIT licence with two exceptions.
  - `564_trans_page_curl.splash` ports `InvertedPageCurl.glsl`, adapted by
    Sergey Kosarevsky from Hewlett-Packard's work. Copyright 2010
    Hewlett-Packard Development Company, L.P., under the BSD 3-Clause licence.
  - `565_trans_stereo_viewer.splash` ports Ted Schundler's `StereoViewer.glsl`.
    Copyright 2016 Theodore K Schundler, under the BSD 2-Clause licence.
- `645_trans_distortion.splash` ports the fragment shader from
  [robin-dela/hover-effect](https://github.com/robin-dela/hover-effect).
  Copyright 2018 Robin Delaporte and Aarni Koskela, under the MIT licence.

## Helpers cited in the ports' notices

- `580_trans_perlin.splash` and `581_trans_burn_noise.splash` cite
  [Morgan McGuire's 2D noise](https://www.shadertoy.com/view/4dS3Wd),
  which he released under a BSD licence.
- `583_trans_luminance_melt.splash` cites Ian McEwan and Ashima Arts'
  MIT-licensed simplex noise from [ashima/webgl-noise](https://github.com/ashima/webgl-noise).
- `571_trans_hsv_fade.splash` cites [lolengine's RGB/HSV conversion functions](http://lolengine.net/blog/2013/07/27/rgb-to-hsv-in-glsl).
- `570_trans_defocus_blur.splash` cites the [spite/Wagner Poisson disk blur shader](https://github.com/spite/Wagner/blob/master/fragment-shaders/poisson-disc-blur-fs.glsl).
