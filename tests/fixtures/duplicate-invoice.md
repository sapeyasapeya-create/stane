# Duplicate invoice scenario

Append to the invoice guard in a test copy.

```stane
scenario "A matching invoice can still be a duplicate" {
    request new Args { proposedPence: 18450 }
    facts new Facts { recordedPence: 18450, duplicate: true }
    approved true
    expect Reject(Duplicate)
}
```
