# ecdsafail — Winner Bake & Submit

Complete handling procedure after a WINNER is confirmed. Every step has an explicit STOP gate; **if any step fails, stop immediately and do not proceed**.

> **Subagent invocation**: this document is run standalone by an independent subagent. Execute §1–§6 in order,
> report the results to the main agent after the §5 commit completes (commit hash, final score, frontier comparison), then shut down.
> The §6 Mac-side submit is performed manually by the user and is not part of this subagent's responsibility.

---

## §1 Confirm the WINNER (STOP gate)

```bash
WINNER=$(cat /tmp/WINNER)
echo "Winner nonce: $WINNER"
```

Find that nonce's verification line in verify.log and confirm it is a genuine 0/0/0:

```bash
grep "$WINNER" /tmp/verify.log
```

**Expected output** (all three fields are 0):
```
<nonce>  classical=0  phase_garbage=0  ancilla_garbage=0  OK
```

> **HARD STOP** — if grep does not find that nonce, or any field is non-zero:
> report `§1 FAIL: nonce $WINNER did not pass 0/0/0 in verify.log`, and stop.

---

## §2 Bake the nonce into the code (STOP gate)

```bash
cd ~/ecdsafail-challenge

# Read the current DIALOG_TAIL_NONCE
OLD_NONCE=$(grep -m1 'DIALOG_TAIL_NONCE' src/point_add/mod.rs \
  | grep -oP '(?<=")[0-9]+(?=")')
echo "OLD_NONCE=$OLD_NONCE  WINNER=$WINNER"

# Replace the first occurrence (the earliest one inside configure_ecdsafail_submission_route)
sed -i "s/set_default_env(\"DIALOG_TAIL_NONCE\", \"${OLD_NONCE}\")/set_default_env(\"DIALOG_TAIL_NONCE\", \"${WINNER}\")/1" \
  src/point_add/mod.rs

# Confirm the replacement result
grep 'DIALOG_TAIL_NONCE' src/point_add/mod.rs | head -3
```

> **HARD STOP** — if the first line still shows `OLD_NONCE` instead of `WINNER`:
> the sed replacement failed (the OLD_NONCE extraction may be wrong); report the error and stop. Do not hand-hack the file.

---

## §3 Official eval (HARD STOP gate)

This is the most critical gate. **Only continue if 0/0/0 + OK + score < frontier are ALL satisfied.**

```bash
cd ~/ecdsafail-challenge
\
  cargo run --release --quiet --bin eval_circuit 2>&1 | tail -20
```

Acceptance checklist (check each item):
- [ ] `classical mismatches    : 0`
- [ ] `phase-garbage batches   : 0`
- [ ] `ancilla-garbage batches : 0`
- [ ] `ROW: <avg_tof>  <qubits>  OK` (not FAIL)
- [ ] `score = avg_tof × qubits < frontier_score`

> **HARD STOP** — if any item is not satisfied:
> - mismatches non-zero or phase-garbage non-zero: the nonce is invalid; revert mod.rs (`git checkout -- src/point_add/mod.rs`), report the failure, and stop.
> - score ≥ frontier: the optimization has been overtaken by the frontier; report `§3 FAIL: score is not better than frontier` and stop.

Record the final eval numbers: `avg_tof=X  qubits=Y  score=X×Y`

---

## §4 Check whether the frontier was overtaken during the hunt

```bash
git fetch origin
git log origin/main --oneline -3
```

Compare the timestamp of the latest `origin/main` commit against this optimization's base commit:
- If origin/main has new commits (someone submitted a better score), re-assess whether our score is still the best.
- Check the latest commit message: `git log origin/main --oneline -1` (the message contains the score). If the message has no score, measure the new frontier score directly with `git stash && cargo run --release --quiet --bin eval_circuit 2>&1 | grep ROW: && git stash pop`.

> **HARD STOP** — if the new frontier's score ≤ our score (i.e. we are no longer the best):
> report `§4 FAIL: frontier has been updated, our score is no longer the best`, stop, and wait for the main agent to re-assess.

---

## §5 Local commit (final step, no push)

**Never `git push`.**

```bash
cd ~/ecdsafail-challenge
git add src/point_add/mod.rs
git commit -m "Beat frontier: <optimization description> + clean nonce ${WINNER}"
git log --oneline -3
```

The `<optimization description>` in the commit message must state: which knob / lever was changed and the expected effect (e.g. `KAL_FOLD 18→17 (-638k score)`).

After the commit completes, report to the main agent:
```
§5 DONE
commit: <hash>
score: avg_tof=X  qubits=Y  total=X×Y
vs frontier: Δ=<negative, i.e. better>
nonce: $WINNER
```

---

## §6 Mac-side submission (user manual, subagent does NOT execute)

The subagent shuts down after §5 completes. The following steps are performed by **the user on the local Mac**:

```bash
# Sync machine3's code onto the Mac
cd ~/Documents/brevis/ecdsafail-challenge
git fetch machine3   # or rsync / scp src/point_add/mod.rs

# Submit after confirming the score is still the best
ecdsafail submit --note-file submission-note.md --model "<your-model>"
```

The submission note must state:
- Which knob was changed, citing the corresponding lever in [ecdsafail-peak-reduction](./skills/ecdsafail-peak-reduction/SKILL.md) or [ecdsafail-toffoli-reduction](./skills/ecdsafail-toffoli-reduction/SKILL.md)
- The local eval score (avg_tof × qubits)
- Which tools were used (fast-screen, gpu-nonce analyzers, etc.)
