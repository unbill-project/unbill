---
core.name: Invariant Well Formedness
core.desc: Bills have bounded signed totals and positive share weights for ledger members.
core.category:
  - core.concept
core.belongs:
  - formal-invariants
core.refines:
  - data-model
---

Well-formedness.

Bill totals are signed and bounded in magnitude. Both sides have at least
one participant and each weight is a positive integer.
Every share is attributed to an actual participant of the bill.
The payer is a known member of the ledger.

These are preconditions for the other invariants.
Conservation and split completeness assume well-formed inputs.
