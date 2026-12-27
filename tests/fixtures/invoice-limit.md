# Inclusive invoice limit scenarios

Append to the invoice guard in a test copy.

```stane
scenario "At the inclusive cap" {
    request new Args { proposedPence: 500000 }
    facts new Facts { recordedPence: 500000, duplicate: false }
    approved true
    expect Apply(QueueReview)
}

scenario "One penny above the cap" {
    request new Args { proposedPence: 500001 }
    facts new Facts { recordedPence: 500001, duplicate: false }
    approved true
    expect Reject(InvalidAmount)
}
```
