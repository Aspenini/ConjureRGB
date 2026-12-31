# Starry Night

`assets/effects/starry-night.rexf` gives the same impression as the effect of that name in ASUS's Armoury
Crate. It is a new description of the behavior in REXF, not a port.

## What the original does

This was measured in the fourth recording of the [ASUS controller](../hardware/asus-aura.md): 58 seconds
of the effect in red, 739 frames 0.078 s apart, on the 360 lights of the three ARGB headers.

- Each light pulses by itself. Its level is 255 sin⁴(π *n* / 36) in frame *n*, on average 3 of 255 away
  from what was recorded. A pulse lasts 36 frames, or 2.8 s.
- About every 79 frames, or 6.2 s, a light is dark for 16 frames, or 1.25 s. That starts and ends at any
  point of the pulse, so lights go out and come on suddenly as well as softly.
- When the pulse and the dark spell fall differs from light to light, without a pattern along the strip.
- All lights have the one color chosen. The background is black.

The notes of others agree: on keyboards the effect is
[drawn by ASUS's software](https://github.com/seerge/g-helper/issues/3120) too, with a
[pulse of 36 frames](https://github.com/OpenGamingCollective/asusctl/issues/502).

## The same in REXF

REXF has no randomness. A gradient that repeats thousands of times across the canvas does the same job:
two lights side by side read it at unrelated points. It is radial, as a linear one would give evenly
spaced lights evenly spaced points, which looks like movement.

- The `sine` easing from black to white and back is sin². Two such layers multiplied are sin⁴.
- A third layer, with a center of its own, holds white for 79.8 % of its length and black for the rest.
- In 61.8 s there are 22 pulses and 10 dark spells, so the effect repeats without a jump.

## Differences

- The pulse goes on during a dark spell. In the original it falls behind by about 9 frames, which shows
  only in where the light comes back.
- The lights are scattered evenly. In the original they are slightly in step, so the whole strip gets a
  little brighter and darker.
- It is drawn at the full frame rate, not at 13 frames a second, so the pulses are smoother.
- Two lights at the same place on the canvas twinkle together.
