# Security policy

## Reporting a vulnerability

Report a vulnerability in foldParse privately through GitHub's private vulnerability reporting:
the repository's **Security** tab, then **Report a vulnerability**.

foldParse parses untrusted files. A panic, out-of-bounds access, unbounded allocation or
non-termination reached from parsing a file is a vulnerability here, even without a
memory-safety consequence. A panic in test code, examples, benchmarks or the fuzz harnesses is
not.

To help triage, please include:

- A description of the issue and its impact.
- The input that triggers it, minimized if you can.
- The affected commit hash.
- How you would like to be credited, if you want to be.

## Disclosure policy

As a reporter, you can expect:

- An acknowledgment within 72 hours.
- A fix for a valid issue, and a dialog while it is made.
- Disclosure at the fix or at 90 days, whichever comes first.
- Credit, if you want it.
