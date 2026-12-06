- [x] 2026-12-06 (Mac, *found in review* of #72): **check.sh's down-machine skip owed a check for a working tree and passed silently when nothing ran.** With `-w` a skipped machine was added to `owed-checks.md` under HEAD, which isn't what was tested; it now prints "skipped (down), working tree: nothing owed". A run where every machine asked for is down printed only the skipped lines and exited 0; it now also prints "nothing ran". `scripts/check-down-test.mjs` gains both cases (failed first).
  - [x] Mac

- [ ] 2026-12-06 (Linux, *found in testing* of #74): **`a_tone_played_is_heard_with_its_time_level_and_pitch` fails while anything else plays sound on the machine.** It listens to the speaker, so Microsoft Edge playing on the Linux machine was heard as one 11 s sound from 0 s (`timed_out: true`) in two runs; the rest of the Linux run passed with that test skipped. It should listen to its own tone only, or skip with a message when other streams are playing.
  - [ ] Linux
