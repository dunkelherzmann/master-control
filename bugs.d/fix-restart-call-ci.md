- [x] 2026-12-07 (Mac, *found in testing*: GitHub Actions on main after #80 and #81): **A call could end 30 s after its worker restarted instead of at once.** A worker that is stopping can take in the waiting call's check and never answer it. The check then waited out its whole 30 s, and `a_call_ends_with_a_clear_error_when_its_worker_restarts_under_it` failed on the macOS runner ("the call ended soon after the worker restarted: Timeout"). A check now waits at most the time between two checks (never less than 2 s); one left unanswered changes nothing, and the next one finds the restart. New test `a_call_ends_soon_after_a_restart_even_when_a_check_went_unanswered` (a listener on the worker's port that takes connections and says nothing) failed first.
  - [x] Mac
  - [x] Linux
  - [x] Windows

- [ ] 2026-12-07 (Mac, *found in testing* of #84, GitHub Actions run 47731586052): **`workers_announce_themselves_and_are_found_again_after_moving` failed once on the macOS runner.** After the worker restarted on another port, the 4 s scan heard no announcement (`heard` empty at master_and_worker.rs:319, "index out of bounds: the len is 0"); it passed in the same commit's other runs and in about 60 runs before. The worker announces when it starts and then every 2 s, so a 4 s scan should hear two; the cause isn't found yet.
  - [ ] Mac
