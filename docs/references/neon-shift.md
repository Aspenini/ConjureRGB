# Neon Shift

`assets/effects/neon-shift.rexf` gives the same impression as the SignalRGB effect of that name. It is
a new description of the behavior in REXF, not a port.

## What the original does

It holds four target colors, all fully saturated: hues 322°, 280°, 230° and 202° with lightness 35, 25,
26 and 35 %. In every frame it paints the current target over the whole canvas with 5 % opacity, and
after a number of frames set by its speed it moves on to the next. The picture therefore approaches
each color quickly at first and slowly later, and never quite arrives.

At speed 50 a color lasts 41 frames. At 60 frames a second a round of four takes
4 × 41 / 60 = 2.7333 s.

## The same in REXF

After *n* frames, 0.95ⁿ of the distance to the target is left. That is an exponential, which REXF has
as an easing: with 41 frames to a step its rate is −41 · ln 0.95 = 2.1030.

An exponential easing starts and ends on its stops, while the original turns before it arrives. The
stops are therefore the colors where it turns, found by solving for the repeating state:

| Target | Turning color |
| --- | --- |
| hsl(322, 100%, 35%) | `#9d0c78` |
| hsl(280, 100%, 25%) | `#5e027f` |
| hsl(230, 100%, 26%) | `#0b1484` |
| hsl(202, 100%, 35%) | `#0166ad` |

## Differences

- Time is measured in seconds, so the effect runs at one speed whatever the frame rate. The original
  counts frames.
- It starts in its repeating state, without the original's fade from black.
- Its colors can be changed.
