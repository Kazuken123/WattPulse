## Summary

<!-- Briefly describe what this pull request changes and why. -->

## Related Issue

<!-- e.g. Fixes #123 -->

## Type of Change

- [ ] Bug fix (non-breaking change fixing an issue)
- [ ] New feature (non-breaking change adding functionality)
- [ ] Breaking change (fix or feature causing existing behavior to change)
- [ ] Documentation / Community health update

## Verification

Please list the checks you ran locally:

- [ ] `npx tsc --noEmit`
- [ ] `npm test`
- [ ] `npm run build:renderer`
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml`
- [ ] `npm --prefix enterprise/server run build && npm --prefix enterprise/server test`

## Checklist

- [ ] My changes follow the repository conventions and [CONTRIBUTING.md](CONTRIBUTING.md)
- [ ] I added or updated unit tests for changed behavior
- [ ] I did not include secrets, local `.env` files, or build artifacts
