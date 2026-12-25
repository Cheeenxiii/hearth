# Real-hardware log

One entry per session on a real machine (test level 4, see [ADR 0005](adr/0005-four-level-cloud-validation.md)), or on a rented machine with a real GPU for what [ARCHITECTURE.md](../ARCHITECTURE.md#unproven-until-real-hardware) assigns to one. No milestone depends on a session. When a session shows something the cloud did not, the difference is fed back into a hardware twin under `tests/twins/` or a recording replayed in CI.

To try Hearth on a machine for the first time, make the self-test drive ([how](../CONTRIBUTING.md#build-and-test)). The Anbernic handhelds with an H700 have [a guide](first-try-h700.md).

## Entry format

```
### YYYY-MM-DD: vendor product (DMI sys_vendor / product_name / product_version)
- Image: version and sha256 digest
- Kernel: version
- Scenario: what was run
- Result: passed / failed / blocked, per check
- Report: location of the folder that the [self-test drive](adr/0061-a-drive-that-tests-a-machine.md) wrote
- Differences from the cloud: what the VM or twin did not show, and the follow-up change
```

## Entries

None.
