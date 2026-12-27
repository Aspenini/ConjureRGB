# CONJURE_live

An extension to [REXF](../SPECIFICATION.md) for effects that follow the sound a computer plays, a
temperature or power use. It names parameters whose value comes from a reading instead of a person.

The effect stays an ordinary REXF file. Section 6.2 lets a host supply a value for any parameter, and
that is all a host does here, many times a second. A reader that does not know the extension shows the
effect with the parameters' defaults, so list it in `extensionsUsed` and not in `extensionsRequired`.

This text is available under [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/).

## Data

```json
"extensionsUsed": ["CONJURE_live"],
"extensions": {
  "CONJURE_live": {
    "parameters": {
      "beat": { "input": "sound.bass" },
      "heat": { "input": "gpu.temperature", "from": 40, "to": { "param": "hot" } }
    }
  }
}
```

`parameters` maps the `id` of a `number` parameter to:

| Member | Default | Meaning |
| --- | --- | --- |
| `input` | required | What to follow, see below |
| `from`, `to` | see below | The readings that give the parameter's `min` and `max`: a number, or `{ "param": id }` for the value of another `number` parameter |

| `input` | Reading | `from`, `to` |
| --- | --- | --- |
| `sound.level` | Loudness of everything the computer plays | 0, 1 |
| `sound.bass`, `sound.middle`, `sound.treble` | Loudness up to about 150 Hz, up to about 2500 Hz, and above | 0, 1 |
| `sound.pitch` | How high the sound is; the middle is what has been usual for the last several seconds | 0, 1 |
| `sound.flow` | A position that moves on with the sound, jumps ahead on beats, and starts over at 1 | 0, 1 |
| `gpu.temperature` | The warmest graphics card, in degrees Celsius | 40, 80 |
| `cpu.power` | What all processors together use, in watts | 40, 160 |

Loudness is 0 in silence and 1 at the loudest of the last several seconds, so that the volume setting
does not matter.

`sound.flow` suits the `phase` of a gradient, or `at` in a palette, whose `wrap` is `repeat`: starting
over then cannot be seen. How a host finds pitch and beats is up to it.

## Value

With `s = clamp((reading - from) / (to - from), 0, 1)`, the value is `min + (max - min) * s`. If `to` is
not above `from`, `s` is 1 when the reading is at least `from`, and 0 otherwise.

The parameter keeps its default while there is no reading, and when the entry names an unknown input or
something that is not a `number` parameter. Hosts should not offer these parameters as settings.

A host that listens to sound should do so only while an effect needs it, and should not store it.
