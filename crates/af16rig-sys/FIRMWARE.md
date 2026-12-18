# Static routing evidence for 16Rig 2.0.1.90

The ZIP package SHA-256 is `b03752a0d2338b2285c4d36c73cec086db31e82aa3690703b20ab876237ab252`.
The UI image SHA-256 is `7ce6e262ff88de521cb4f5687c07af83c4394b9efb623011027cba4e0a341c5e`.
Addresses below use Thumb disassembly of the UI image at 0x08000000,
consistent with its reset vector 0x0800235d. No device access is required.

## MIDI activity

The management task at 0x080ab1a8 accumulates a 16-bit value in r11.
At 0x080ab630 it copies that value into r5. The fallback call at
0x080ab75c passes parameter 5, index 0 and r5. The inline path stores the
same parameter and value before clearing the accumulator at 0x080ab698.

Input queue names, queue handles and task branches establish the input ordering.
Output labels are inferred from the paired peripheral handlers. Directions
are relative to the rig. This is static evidence, pending isolated MIDI tests.

| Bit | Meaning | Evidence |
|---|---|---|
| 8 | USB Device input | 0x080ab5fc, handler 0x080a6b64, queue 0x240115f8 |
| 9 | USB Host input | 0x080ab23a, handler 0x080a70f8, queue 0x240115d4 |
| 10 | DIN 1 input | 0x080ab5ea, handler 0x080a53ec, queue 0x240115d8 |
| 0 | USB Device output | 0x080ab27c, handler 0x080a6a20 |
| 1 | USB Host output | 0x080ab28c, handler 0x080a71b4 |
| 2, 3 | DIN outputs in peripheral order | 0x080ab262 and 0x080ab26c, handlers 0x080a54b4 and 0x080a55c4 |
| 4 | Sync output, inferred | 0x080ab24e, handler 0x080a4ae8 processes realtime MIDI at 0x080a4b3e |
| 5 | Internal mixer, tentative | 0x080ab29a, handler 0x080a3c54. Leave unlabeled until verified |

Queue setup at 0x080aa416–0x080aa446 links handles to descriptors at
0x080d8b9c, 0x080d8bb4 and 0x080d8b48. The output bit packing is at
0x080ab29e–0x080ab2c6. Preserve unknown bits in raw displays.

## Audio routing

The bank 1 word-offset table at 0x080d7918 places parameter 64 at word
624 and the next parameter at 686. Parameters 93 and 94 start at 824 and
828 respectively. Initialization at 0x080a192a–0x080a1948 passes
(64, 60, 0xa0) and (64, 61, 0xa1) to 0x0809dd48. This supports a loopback
interpretation given manual §10.1.1, but does not establish editability.
Keep only 60 public destinations.

On the ordinary path through 0x0809a496–0x0809a55e, parameter 63 must be
1 for Cue to override parameter 64. The firmware tests parameter 93 first,
then 94, using word index destination >> 4 and bit destination & 15.
The internal results 0xc6 and 0xc7 are not evidence of valid parameter 64
writes. Special monitor paths exist earlier in the function. A stored plan
can retain Cue assignments while Cue mode is inactive.
