## Summary

Describe what changed and why.

## Type of change

- [ ] `feat`: new capability
- [ ] `fix`: bug fix
- [ ] `docs`: documentation only
- [ ] `test`: tests only
- [ ] `refactor`: internal change without behavior change
- [ ] `ci` / `chore`: workflow, config, or maintenance

## Checklist

- [ ] `cargo fmt --check` passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes
- [ ] `cargo test` passes (offline; no network access)
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` passes
- [ ] Tests added or updated for behavior changes (using fixtures / mocks)
- [ ] No secrets, tokens, or runtime directories (`.night-shift/`, `.night-shift-demo/`) committed
- [ ] Dry-run / read-only safety preserved (no GitHub write code added)
