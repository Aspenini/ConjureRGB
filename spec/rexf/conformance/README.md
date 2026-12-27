# Conformance data

[`cases.json`](cases.json) holds expected colours and documents that must be rejected.

```jsonc
{
  "specification": "1.0",
  "tolerance": 1,                    // allowed difference per 8-bit component
  "cases": [{
    "name": "…",
    "file": "../examples/layers.rexf",  // or "document": { … } in place
    "parameters": { "bands": 3 },       // supplied values; may be absent
    "samples": [[t, x, y, "#rrggbb"], …]
  }],
  "invalid": [{ "name": "…", "document": { … } }]
}
```

Sample points stay clear of exact discontinuities (step edges, jumps), where the last bit of a
floating-point result would decide the answer. Loop boundaries are included on purpose: they fall on
values that binary64 represents exactly.

`generate.py` wrote the expected colours. It is a second reader, written from the specification and
sharing no code with the Rust one, so agreement between the two says something about both. It needs
only Python 3 and is not part of any application:

```
python generate.py            # rewrite cases.json
python generate.py --check    # compare without writing
```
