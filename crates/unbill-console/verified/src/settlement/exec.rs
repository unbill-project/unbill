// Verified balance settlement: greedy creditor-debtor matching.
// Proves conservation: sum of transaction amounts == sum of positive balances.

use super::effective;
use super::proof;
use super::spec;
use unbill_model_verified::ledger::exec::*;
use unbill_model_verified::ledger::proof::*;
use unbill_model_verified::ledger::spec::*;
use vstd::prelude::*;
use vstd::slice::SliceAdditionalExecFns;

verus! {

/// A settlement transaction (runtime).
pub struct Transaction {
    pub from_user_id: u128,
    pub to_user_id: u128,
    pub amount_cents: i64,
}

impl View for Transaction {
    type V = spec::TransactionSpec;
    open spec fn view(&self) -> spec::TransactionSpec {
        spec::TransactionSpec {
            from_user_id: self.from_user_id,
            to_user_id: self.to_user_id,
            amount_cents: self.amount_cents as int,
        }
    }
}

/// Convert exec transactions to spec.
pub open spec fn transactions_to_specs(ts: Seq<Transaction>) -> Seq<spec::TransactionSpec> {
    Seq::new(ts.len() as nat, |i: int|
        spec::TransactionSpec {
            from_user_id: ts[i].from_user_id,
            to_user_id: ts[i].to_user_id,
            amount_cents: ts[i].amount_cents as int,
        }
    )
}

/// Settle a balance vector into transactions.
/// Input: user_ids and corresponding balances where positive = creditor, negative = debtor.
/// Balances must sum to zero.
pub fn compute_from_balances(
    user_ids: &Vec<u128>,
    balances: &Vec<i64>,
) -> (transactions: Vec<Transaction>)
    requires
        user_ids.len() == balances.len(),
        spec::balances_wf(balances@),
    ensures
        spec::settle_ensures(balances@, transactions_to_specs(transactions@)),
        // Idempotence: zero balances ⟹ no transactions.
        (forall|i: int| 0 <= i < balances@.len() ==> balances@[i] == 0i64)
            ==> transactions@.len() == 0,
{
    // Separate into creditors and debtors.
    let mut creditor_ids: Vec<u128> = Vec::new();
    let mut creditor_amounts: Vec<i64> = Vec::new();
    let mut debtor_ids: Vec<u128> = Vec::new();
    let mut debtor_amounts: Vec<i64> = Vec::new();

    let ghost mut cred_sum: int = 0;
    let ghost mut debt_sum: int = 0;

    let mut i: usize = 0;
    while i < balances.len()
        invariant
            i <= balances.len(),
            user_ids.len() == balances.len(),
            creditor_ids.len() == creditor_amounts.len(),
            debtor_ids.len() == debtor_amounts.len(),
            spec::balances_wf(balances@),
            forall|j: int| 0 <= j < creditor_amounts.len() ==>
                #[trigger] creditor_amounts@[j] > 0,
            forall|j: int| 0 <= j < debtor_amounts.len() ==>
                #[trigger] debtor_amounts@[j] > 0,
            cred_sum == spec::positive_sum(balances@.subrange(0, i as int)),
            cred_sum == spec::seq_sum(creditor_amounts@),
            debt_sum == spec::seq_sum(debtor_amounts@),
            cred_sum - debt_sum == spec::seq_sum(balances@.subrange(0, i as int)),
        decreases balances.len() - i,
    {
        // sirno:witness:formal-verification:begin
        assert(i < balances.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let b = balances[i];
        // sirno:witness:formal-verification:end
        proof {
            assert(balances@.subrange(0, (i + 1) as int).drop_last()
                =~= balances@.subrange(0, i as int));
            assert(balances@.subrange(0, (i + 1) as int).last() == balances@[i as int]);
        }
        if b > 0 {
            proof {
                proof::seq_sum_push(creditor_amounts@, b);
                cred_sum = cred_sum + b as int;
            }
            // sirno:witness:formal-verification:begin
            assert(i < user_ids.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            {
                creditor_ids.push(user_ids[i]);
            }
            // sirno:witness:formal-verification:end
            creditor_amounts.push(b);
        } else if b < 0 {
            // sirno:witness:formal-verification:begin
            assert(b > i64::MIN);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            let neg_b: i64 = -b;
            // sirno:witness:formal-verification:end
            proof {
                proof::seq_sum_push(debtor_amounts@, neg_b);
                debt_sum = debt_sum + neg_b as int;
            }
            // sirno:witness:formal-verification:begin
            assert(i < user_ids.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            {
                debtor_ids.push(user_ids[i]);
            }
            // sirno:witness:formal-verification:end
            debtor_amounts.push(neg_b);
        }
        // sirno:witness:formal-verification:begin
        assert(i < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            i = i + 1;
        }
        // sirno:witness:formal-verification:end
    }

    proof {
        assert(balances@.subrange(0, balances@.len() as int) =~= balances@);
    }

    let ghost original_credit_total: int = cred_sum;

    proof {
        proof::range_sum_eq_seq_sum(creditor_amounts@);
        proof::range_sum_eq_seq_sum(debtor_amounts@);
        assert(balances@.subrange(0, balances@.len() as int) =~= balances@);
    }

    // Greedy matching loop.
    let mut transactions: Vec<Transaction> = Vec::new();
    let ghost mut emitted_sum: int = 0;
    let mut ci: usize = 0;
    let mut di: usize = 0;

    while ci < creditor_amounts.len() && di < debtor_amounts.len()
        invariant
            ci <= creditor_amounts.len(),
            di <= debtor_amounts.len(),
            creditor_ids.len() == creditor_amounts.len(),
            debtor_ids.len() == debtor_amounts.len(),
            forall|j: int| ci as int <= j < creditor_amounts.len() ==>
                #[trigger] creditor_amounts@[j] >= 0,
            forall|j: int| di as int <= j < debtor_amounts.len() ==>
                #[trigger] debtor_amounts@[j] >= 0,
            emitted_sum + spec::range_sum(creditor_amounts@, ci as int, creditor_amounts@.len() as int)
                == original_credit_total,
            emitted_sum + spec::range_sum(debtor_amounts@, di as int, debtor_amounts@.len() as int)
                == original_credit_total,
            emitted_sum >= 0,
            emitted_sum == spec::transaction_sum(transactions_to_specs(transactions@)),
            spec::all_positive_transactions(transactions_to_specs(transactions@)),
        decreases
            (creditor_amounts.len() - ci) + (debtor_amounts.len() - di),
    {
        // sirno:witness:formal-verification:begin
        assert(ci < creditor_amounts.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let credit = creditor_amounts[ci];
        assert(di < debtor_amounts.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let debt = debtor_amounts[di];
        // sirno:witness:formal-verification:end

        if credit == 0 {
            proof {
                proof::range_sum_step(creditor_amounts@, ci as int, creditor_amounts@.len() as int);
            }
            // sirno:witness:formal-verification:begin
            assert(ci < usize::MAX);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            {
                ci = ci + 1;
            }
            // sirno:witness:formal-verification:end
        } else if debt == 0 {
            proof {
                proof::range_sum_step(debtor_amounts@, di as int, debtor_amounts@.len() as int);
            }
            // sirno:witness:formal-verification:begin
            assert(di < usize::MAX);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            {
                di = di + 1;
            }
            // sirno:witness:formal-verification:end
        } else {
            let amount: i64 = if credit <= debt { credit } else { debt };
            assert(amount > 0);
            assert(amount <= credit);
            assert(amount <= debt);

            let ghost old_transactions = transactions@;

            // sirno:witness:formal-verification:begin
            assert(di < debtor_ids.len());
            assert(ci < creditor_ids.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertions")]
            {
                transactions.push(Transaction {
                    from_user_id: debtor_ids[di],
                    to_user_id: creditor_ids[ci],
                    amount_cents: amount,
                });
            }
            // sirno:witness:formal-verification:end

            // sirno:witness:formal-verification:begin
            assert(i64::MIN as int <= credit as int - amount as int <= i64::MAX as int);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            let new_credit: i64 = credit - amount;
            assert(i64::MIN as int <= debt as int - amount as int <= i64::MAX as int);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            let new_debt: i64 = debt - amount;
            // sirno:witness:formal-verification:end

            proof {
                assert(transactions@.drop_last() =~= old_transactions);
                assert(transactions@.last().amount_cents == amount);

                let new_specs = transactions_to_specs(transactions@);
                let old_specs = transactions_to_specs(old_transactions);
                assert(new_specs.len() == old_specs.len() + 1);
                assert(new_specs.last().amount_cents == amount as int);
                assert(new_specs.drop_last() =~= old_specs);
                proof::transaction_sum_push(old_specs, new_specs.last());

                assert forall|i: int| 0 <= i < new_specs.len()
                    implies (#[trigger] new_specs[i]).amount_cents > 0
                by {
                    if i < old_specs.len() {
                        assert(new_specs[i] == old_specs[i]);
                    }
                }

                proof::range_sum_update(
                    creditor_amounts@, ci as int,
                    creditor_amounts@.len() as int, ci as int, new_credit,
                );
                proof::range_sum_update(
                    debtor_amounts@, di as int,
                    debtor_amounts@.len() as int, di as int, new_debt,
                );
                emitted_sum = emitted_sum + amount as int;
            }

            creditor_amounts.set(ci, new_credit);
            debtor_amounts.set(di, new_debt);

            if new_credit == 0 {
                // sirno:witness:formal-verification:begin
                assert(ci < usize::MAX);
                #[allow(
                    clippy::arithmetic_side_effects,
                    reason = "Arithmetic safety proved by the preceding Verus assertion"
                )]
                {
                    ci = ci + 1;
                }
                // sirno:witness:formal-verification:end
            }
            if new_debt == 0 {
                // sirno:witness:formal-verification:begin
                assert(di < usize::MAX);
                #[allow(
                    clippy::arithmetic_side_effects,
                    reason = "Arithmetic safety proved by the preceding Verus assertion"
                )]
                {
                    di = di + 1;
                }
                // sirno:witness:formal-verification:end
            }
        }
    }

    proof {
        if ci >= creditor_amounts.len() {
        } else {
            assert(spec::range_sum(debtor_amounts@, di as int, debtor_amounts@.len() as int) == 0);
            proof::range_sum_nonneg(creditor_amounts@, ci as int, creditor_amounts@.len() as int);
        }
        // Idempotence: zero balances ⟹ no transactions.
        if forall|i: int| 0 <= i < balances@.len() ==> balances@[i] == 0i64 {
            proof::settlement_idempotent(balances@, transactions_to_specs(transactions@));
        }
    }

    transactions
}

// ---------------------------------------------------------------------------
// Balance accumulation
// ---------------------------------------------------------------------------

/// Balance bound predicate: |balance| < n * bal_M().
/// Used as an invariant: after processing n bills, each balance satisfies this.
pub open spec fn bal_bounded(bal: i64, n: int) -> bool {
    bal as int > -(n * spec::bal_M()) && (bal as int) < n * spec::bal_M()
}

/// Compute per-user balances from effective bills in a ledger.
/// Takes effective bill indices; each bill ID determines its own remainder position.
/// Proves: seq_sum(result) == 0 (conservation).
pub fn compute_balances(
    ledger: &LedgerState,
    effective_indices: &Vec<usize>,
) -> (balances: Vec<i64>)
    requires
        spec::compute_settlement_requires(ledger@),
        forall|i: int| 0 <= i < effective_indices.len() ==>
            (#[trigger] effective_indices@[i]) < ledger.bills.len(),
        effective_indices.len() <= ledger.bills.len(),
    ensures
        spec::compute_balances_ensures(
            balances@, ledger.users.len() as int, effective_indices@.len() as int,
        ),
{
    // Bridge spec-level ledger_invariant to exec-level triggers needed by
    // split_shares and find_user_index.
    proof {
        assert forall|bi: int| 0 <= bi < ledger.bills.len()
            implies -(i32::MAX as int) <= ledger.bills@[bi].amount_cents <= i32::MAX as int
            && split_shares_requires(
                shares_to_specs((#[trigger] ledger.bills@[bi]).payers@),
                split_magnitude(ledger.bills@[bi].amount_cents),
            ) && split_shares_requires(
                shares_to_specs(ledger.bills@[bi].payees@),
                split_magnitude(ledger.bills@[bi].amount_cents),
            )
        by {
            ledger_bill_at(*ledger, bi);
            bill_splittable_bridge(ledger.bills@[bi]);
        }

        assert forall|bi: int, s: int| #![trigger ledger.bills@[bi].payers@[s]]
            0 <= bi < ledger.bills.len()
            && 0 <= s < ledger.bills@[bi].payers.len()
            implies exists|k: int| 0 <= k < ledger.users.len()
                && (#[trigger] ledger.users@[k]).user_id
                    == ledger.bills@[bi].payers@[s].user_id
        by {
            ledger_bill_at(*ledger, bi);
            bill_bridge(ledger.bills@[bi]);
            let _ = ledger@.bills[bi].payers[s];
            assert(ledger@.bills[bi].payers[s].user_id == ledger.bills@[bi].payers@[s].user_id);
            let uid = ledger.bills@[bi].payers@[s].user_id;
            assert(ledger@.users.len() == ledger.users.len());
            let k = choose|k: int| 0 <= k < ledger@.users.len()
                && ledger@.users[k].user_id == uid;
            ledger_user_at(*ledger, k);
        }

        assert forall|bi: int, s: int| #![trigger ledger.bills@[bi].payees@[s]]
            0 <= bi < ledger.bills.len()
            && 0 <= s < ledger.bills@[bi].payees.len()
            implies exists|k: int| 0 <= k < ledger.users.len()
                && (#[trigger] ledger.users@[k]).user_id
                    == ledger.bills@[bi].payees@[s].user_id
        by {
            ledger_bill_at(*ledger, bi);
            bill_bridge(ledger.bills@[bi]);
            let _ = ledger@.bills[bi].payees[s];
            assert(ledger@.bills[bi].payees[s].user_id == ledger.bills@[bi].payees@[s].user_id);
            let uid = ledger.bills@[bi].payees@[s].user_id;
            assert(ledger@.users.len() == ledger.users.len());
            let k = choose|k: int| 0 <= k < ledger@.users.len()
                && ledger@.users[k].user_id == uid;
            ledger_user_at(*ledger, k);
        }
    }
    // Initialize balances to 0 for each user.
    let mut balances: Vec<i64> = Vec::new();
    let mut u: usize = 0;
    while u < ledger.users.len()
        invariant
            u <= ledger.users.len(),
            balances.len() == u,
            spec::seq_sum(balances@) == 0,
            forall|k: int| 0 <= k < u ==> (#[trigger] balances@[k]) == 0i64,
        decreases ledger.users.len() - u,
    {
        proof { proof::seq_sum_push(balances@, 0i64); }
        balances.push(0i64);
        // sirno:witness:formal-verification:begin
        assert(u < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            u = u + 1;
        }
        // sirno:witness:formal-verification:end
    }

    // Process each effective bill.
    // Growing bound: after b bills, |balance[k]| < (b+1) * bal_M().
    // Ghost: total bill amounts processed, for positive_sum bound.
    let ghost mut total_amount: int = 0;
    proof { proof::positive_sum_all_zero(balances@); }
    let mut b: usize = 0;
    while b < effective_indices.len()
        invariant
            b <= effective_indices.len(),
            balances.len() == ledger.users.len(),
            spec::seq_sum(balances@) == 0,
            unbill_model_verified::ledger::spec::ledger_invariant(ledger@),
            forall|i: int| 0 <= i < effective_indices.len() ==>
                (#[trigger] effective_indices@[i]) < ledger.bills.len(),
            effective_indices.len() <= ledger.bills.len(),
            forall|bi: int| 0 <= bi < ledger.bills.len() ==> (
                unbill_model_verified::ledger::spec::split_shares_requires(
                    unbill_model_verified::ledger::exec::shares_to_specs((#[trigger] ledger.bills@[bi]).payers@),
                    split_magnitude(ledger.bills@[bi].amount_cents),
                )
                && unbill_model_verified::ledger::spec::split_shares_requires(
                    unbill_model_verified::ledger::exec::shares_to_specs(ledger.bills@[bi].payees@),
                    split_magnitude(ledger.bills@[bi].amount_cents),
                )
            ),
            forall|bi: int, s: int| #![trigger ledger.bills@[bi].payers@[s]]
                0 <= bi < ledger.bills.len() && 0 <= s < ledger.bills@[bi].payers.len() ==>
                exists|k: int| 0 <= k < ledger.users.len()
                    && (#[trigger] ledger.users@[k]).user_id == ledger.bills@[bi].payers@[s].user_id,
            forall|bi: int, s: int| #![trigger ledger.bills@[bi].payees@[s]]
                0 <= bi < ledger.bills.len() && 0 <= s < ledger.bills@[bi].payees.len() ==>
                exists|k: int| 0 <= k < ledger.users.len()
                    && (#[trigger] ledger.users@[k]).user_id == ledger.bills@[bi].payees@[s].user_id,
            ledger.bills.len() <= i32::MAX as usize,
            forall|bi: int| 0 <= bi < ledger.bills.len() ==>
                (#[trigger] ledger.bills@[bi]).amount_cents >= -(i32::MAX as int)
                && ledger.bills@[bi].amount_cents <= i32::MAX as i64,
            // Growing balance bound.
            forall|k: int| 0 <= k < balances.len() ==>
                bal_bounded(#[trigger] balances@[k], b as int + 1),
            // Positive sum tracking.
            spec::positive_sum(balances@) <= total_amount,
            total_amount >= 0,
            total_amount <= b as int * i32::MAX as int,
        decreases effective_indices.len() - b,
    {
        // sirno:witness:formal-verification:begin
        assert(b < effective_indices.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let bill_idx: usize = effective_indices[b];
        assert(bill_idx < ledger.bills.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let bill = &ledger.bills[bill_idx];
        // sirno:witness:formal-verification:end
        // Refunds use the same rounding seed and participant order, reversing only
        // which side receives credit. The stored bill keeps its original roles.
        assert(-(i32::MAX as int) <= bill.amount_cents <= i32::MAX as int);
        #[allow(clippy::arithmetic_side_effects, reason = "The preceding bound excludes i64::MIN")]
        let (amount, payers, payees) = if bill.amount_cents < 0 {
            (-bill.amount_cents, &bill.payees, &bill.payers)
        } else {
            (bill.amount_cents, &bill.payers, &bill.payees)
        };
        assert(amount == split_magnitude(bill.amount_cents));
        // Pre-compute the current balance bound for overflow proofs.
        // bnd = (b+1) * bal_M(). Overflow assertions use bnd instead of spec::bal_M() * (b+1).
        let ghost bnd: int = spec::bal_M() * (b as int + 1);

        let payer_amounts = split_shares(payers, amount, bill.id);
        let payee_amounts = split_shares(payees, amount, bill.id);

        // Ghost: snapshot balances before payer processing.
        let ghost snapshot = balances@;

        // Add payer credits to balances.
        let mut i: usize = 0;
        while i < payer_amounts.len()
            invariant
                i <= payer_amounts.len(),
                payer_amounts.len() == payers.len(),
                balances.len() == ledger.users.len(),
                spec::seq_sum(balances@) == spec::seq_sum(snapshot)
                    + spec::seq_sum(payer_amounts@.subrange(0, i as int)),
                b < effective_indices.len(),
                b as int + 1 <= i32::MAX as int,
                bill_idx < ledger.bills.len(),
                ledger.bills.len() <= i32::MAX as usize,
                amount >= 0,
                amount <= i32::MAX as i64,
                forall|s: int| 0 <= s < payer_amounts.len() ==>
                    (#[trigger] payer_amounts@[s]) >= 0 && payer_amounts@[s] <= amount,
                spec::seq_sum(payer_amounts@) == amount as int,
                forall|s: int| #![trigger payers@[s]]
                    0 <= s < payers.len() ==>
                    exists|k: int| 0 <= k < ledger.users.len()
                        && (#[trigger] ledger.users@[k]).user_id == payers@[s].user_id,
                // Snapshot is fixed; only adds since then.
                snapshot.len() == balances@.len(),
                forall|k: int| 0 <= k < balances.len() ==>
                    (#[trigger] balances@[k]) >= snapshot[k],
                // Snapshot bounds from outer growing bound.
                forall|k: int| 0 <= k < snapshot.len() ==>
                    bal_bounded(#[trigger] snapshot[k], b as int + 1),
                bnd == spec::bal_M() * (b as int + 1),
                // Positive sum: increases by at most the payer amounts processed.
                spec::positive_sum(balances@) <= total_amount
                    + spec::seq_sum(payer_amounts@.subrange(0, i as int)),
            decreases payer_amounts.len() - i,
        {
            // sirno:witness:formal-verification:begin
            assert(i < payers.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            let user_idx = find_user_index(&ledger.users, payers[i].user_id);
            assert(user_idx < balances.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            let old_val = balances[user_idx];
            assert(i < payer_amounts.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            let amt = payer_amounts[i];
            // sirno:witness:formal-verification:end

            // Overflow safety via snapshot bound lemma.
            proof {
                proof::partial_sum_le_total(payer_amounts@, i as int);
                proof::bound_elem_from_nonneg_increase(snapshot, balances@, amount as int);
                // Trigger quantifier for user_idx:
                let snap_raw = snapshot[user_idx as int];
                // bal_bounded(snap_raw, b+1) unfolds to:
                //   snap_raw as int > -((b+1) * bal_M()) && snap_raw as int < (b+1) * bal_M()
                // bnd == bal_M() * (b+1) == (b+1) * bal_M() by commutativity
                assert(bnd == (b as int + 1) * spec::bal_M()) by(nonlinear_arith)
                    requires bnd == spec::bal_M() * (b as int + 1);
                // Prove bnd is bounded: bnd = (b+1)*bal_M() <= i32::MAX*bal_M()
                assert(bnd <= i32::MAX as int * spec::bal_M()) by(nonlinear_arith)
                    requires bnd == (b as int + 1) * spec::bal_M(),
                             b as int + 1 <= i32::MAX as int;
            }
            assert(old_val as int + amt as int <= i64::MAX as int) by(nonlinear_arith)
                requires old_val <= bnd + i32::MAX as int,
                         amt >= 0i64, amt <= i32::MAX as i64,
                         bnd <= i32::MAX as int * (i32::MAX as int + 1);
            assert(old_val as int + amt as int >= i64::MIN as int) by(nonlinear_arith)
                requires old_val >= -bnd, amt >= 0i64;

            // sirno:witness:formal-verification:begin
            assert(i64::MIN as int <= old_val as int + amt as int <= i64::MAX as int);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            let new_val = old_val + amt;
            // sirno:witness:formal-verification:end
            proof {
                proof::positive_sum_update_add(balances@, user_idx as int, new_val);
                proof::seq_sum_update(balances@, user_idx as int, new_val);
                proof::seq_sum_push(payer_amounts@.subrange(0, i as int), payer_amounts@[i as int]);
                assert(payer_amounts@.subrange(0, i as int).push(payer_amounts@[i as int])
                    =~= payer_amounts@.subrange(0, (i + 1) as int));
            }
            balances.set(user_idx, new_val);
            // sirno:witness:formal-verification:begin
            assert(i < usize::MAX);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            {
                i = i + 1;
            }
            // sirno:witness:formal-verification:end
        }
        proof {
            assert(payer_amounts@.subrange(0, payer_amounts@.len() as int) =~= payer_amounts@);
        }

        // Establish bounds on snapshot_payee.
        proof {
            proof::bound_elem_from_nonneg_increase(snapshot, balances@, amount as int);
        }
        let ghost snapshot_payee = balances@;

        // Subtract payee debits from balances.
        let mut j: usize = 0;
        while j < payee_amounts.len()
            invariant
                j <= payee_amounts.len(),
                payee_amounts.len() == payees.len(),
                balances.len() == ledger.users.len(),
                spec::seq_sum(balances@) == spec::seq_sum(snapshot)
                    + spec::seq_sum(payer_amounts@)
                    - spec::seq_sum(payee_amounts@.subrange(0, j as int)),
                b < effective_indices.len(),
                b as int + 1 <= i32::MAX as int,
                bill_idx < ledger.bills.len(),
                ledger.bills.len() <= i32::MAX as usize,
                amount >= 0,
                amount <= i32::MAX as i64,
                spec::seq_sum(payer_amounts@) == amount as int,
                forall|s: int| 0 <= s < payee_amounts.len() ==>
                    (#[trigger] payee_amounts@[s]) >= 0 && payee_amounts@[s] <= amount,
                spec::seq_sum(payee_amounts@) == amount as int,
                forall|s: int| #![trigger payees@[s]]
                    0 <= s < payees.len() ==>
                    exists|k: int| 0 <= k < ledger.users.len()
                        && (#[trigger] ledger.users@[k]).user_id == payees@[s].user_id,
                // Only subtracts since snapshot_payee.
                snapshot_payee.len() == balances@.len(),
                forall|k: int| 0 <= k < balances.len() ==>
                    (#[trigger] balances@[k]) <= snapshot_payee[k],
                // Snapshot_payee sum (for bound_elem_from_nonneg_increase precondition).
                spec::seq_sum(snapshot_payee) == spec::seq_sum(snapshot) + amount as int,
                // Snapshot_payee bounds.
                forall|k: int| 0 <= k < snapshot_payee.len() ==>
                    (#[trigger] snapshot_payee[k]) as int >= snapshot[k] as int
                    && (snapshot_payee[k]) as int <= snapshot[k] as int + amount as int,
                // Original snapshot bounds.
                snapshot.len() == balances@.len(),
                forall|k: int| 0 <= k < snapshot.len() ==>
                    bal_bounded(#[trigger] snapshot[k], b as int + 1),
                bnd == spec::bal_M() * (b as int + 1),
                // Positive sum: payee subs don't increase it.
                spec::positive_sum(balances@) <= total_amount + amount as int,
            decreases payee_amounts.len() - j,
        {
            // sirno:witness:formal-verification:begin
            assert(j < payees.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            let user_idx = find_user_index(&ledger.users, payees[j].user_id);
            assert(user_idx < balances.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            let old_val = balances[user_idx];
            assert(j < payee_amounts.len());
            #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
            let amt = payee_amounts[j];
            // sirno:witness:formal-verification:end

            // Overflow safety via reverse snapshot bound.
            proof {
                proof::partial_sum_le_total(payee_amounts@, j as int);
                proof::bound_elem_from_nonneg_increase(balances@, snapshot_payee, amount as int);
                // Assert commutativity and bound for bnd:
                assert(bnd == (b as int + 1) * spec::bal_M()) by(nonlinear_arith)
                    requires bnd == spec::bal_M() * (b as int + 1);
                assert(bnd <= i32::MAX as int * spec::bal_M()) by(nonlinear_arith)
                    requires bnd == (b as int + 1) * spec::bal_M(),
                             b as int + 1 <= i32::MAX as int;
                // Trigger quantifiers for user_idx:
                let sp_raw = snapshot_payee[user_idx as int];
                let snap_raw = snapshot[user_idx as int];
                let snap_val: int = snap_raw as int;
                // bal_bounded(snap_raw, b+1) → snap_val > -(b+1)*bal_M() = -bnd and snap_val < bnd
                // snapshot_payee bounds: sp_raw >= snap_raw and sp_raw <= snap_raw + amount
                assert(sp_raw as int >= snap_val);
                assert(sp_raw as int <= snap_val + amount as int);
                // old_val <= sp_raw (from payee invariant) and old_val >= sp_raw - amount (from reverse bound)
                assert(old_val as int <= sp_raw as int);
                assert(old_val as int <= bnd + i32::MAX as int);
                assert(old_val as int >= sp_raw as int - amount as int);
                assert(old_val as int >= -bnd - i32::MAX as int);
            }
            assert(old_val as int - amt as int >= i64::MIN as int) by(nonlinear_arith)
                requires old_val >= -bnd - i32::MAX as int,
                         amt >= 0i64, amt <= i32::MAX as i64,
                         bnd >= 0, bnd <= i32::MAX as int * (i32::MAX as int + 1);
            assert(old_val as int - amt as int <= i64::MAX as int) by(nonlinear_arith)
                requires old_val <= bnd + i32::MAX as int, amt >= 0i64;

            // sirno:witness:formal-verification:begin
            assert(i64::MIN as int <= old_val as int - amt as int <= i64::MAX as int);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            let new_val = old_val - amt;
            // sirno:witness:formal-verification:end
            proof {
                proof::positive_sum_update_sub(balances@, user_idx as int, new_val);
                proof::seq_sum_update(balances@, user_idx as int, new_val);
                proof::seq_sum_push(payee_amounts@.subrange(0, j as int), payee_amounts@[j as int]);
                assert(payee_amounts@.subrange(0, j as int).push(payee_amounts@[j as int])
                    =~= payee_amounts@.subrange(0, (j + 1) as int));
            }
            balances.set(user_idx, new_val);
            // sirno:witness:formal-verification:begin
            assert(j < usize::MAX);
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "Arithmetic safety proved by the preceding Verus assertion"
            )]
            {
                j = j + 1;
            }
            // sirno:witness:formal-verification:end
        }
        proof {
            assert(payee_amounts@.subrange(0, payee_amounts@.len() as int) =~= payee_amounts@);
        }

        // Re-establish growing bound: bal_bounded(bal[k], b+2).
        proof {
            proof::bound_elem_from_nonneg_increase(balances@, snapshot_payee, amount as int);
            assert forall|k: int| 0 <= k < balances.len()
                implies bal_bounded(#[trigger] balances@[k], b as int + 2)
            by {
                assert(balances@[k] <= snapshot_payee[k]);
                assert(snapshot_payee[k] as int <= snapshot[k] as int + amount as int);
                assert(bal_bounded(snapshot[k], b as int + 1));
                assert(snapshot_payee[k] as int <= balances@[k] as int + amount as int);
                assert(snapshot_payee[k] as int >= snapshot[k] as int);
            }
        }

        proof { total_amount = total_amount + amount as int; }
        // sirno:witness:formal-verification:begin
        assert(b < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            b = b + 1;
        }
        // sirno:witness:formal-verification:end
    }

    // Final: bal_bounded(bal[k], b+1) where b+1 <= i32::MAX+1.
    // bal_M() * (i32::MAX+1) = 2^31 * 2^31 = 2^62 < i64::MAX.
    proof {
        assert forall|k: int| 0 <= k < balances.len()
            implies (#[trigger] balances@[k]) > i64::MIN && balances@[k] < i64::MAX
        by {
            assert(bal_bounded(balances@[k], b as int + 1));
            assert(spec::bal_M() * (b as int + 1) <= spec::bal_M() * (i32::MAX as int + 1)) by(nonlinear_arith)
                requires b as int + 1 <= i32::MAX as int + 1;
        }
        // positive_sum <= total_amount <= effective_indices.len() * i32::MAX <= i32::MAX^2 < i64::MAX.
        assert(spec::positive_sum(balances@) <= total_amount);
        // When no effective bills, total_amount == 0, so positive_sum == 0.
        if effective_indices@.len() == 0 {
            proof::positive_sum_nonneg(balances@);
        }
    }

    balances
}

/// Find the index of a user_id in the users list.
/// Requires: the user exists (guaranteed by ledger_invariant + bill_well_formed).
pub fn find_user_index(users: &Vec<User>, user_id: u128) -> (idx: usize)
    requires
        exists|i: int| 0 <= i < users.len() && (#[trigger] users@[i]).user_id == user_id,
    ensures
        idx < users.len(),
{
    let mut k: usize = 0;
    while k < users.len()
        invariant
            k <= users.len(),
            forall|j: int| 0 <= j < k ==> (#[trigger] users@[j]).user_id != user_id,
            exists|i: int| k <= i < users.len() && (#[trigger] users@[i]).user_id == user_id,
        decreases users.len() - k,
    {
        // sirno:witness:formal-verification:begin
        assert(k < users.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        if users[k].user_id == user_id {
            return k;
        }
        assert(k < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            k = k + 1;
        }
        // sirno:witness:formal-verification:end
    }
    proof { assert(false); }
    0
}

// ---------------------------------------------------------------------------
// Split shares
// ---------------------------------------------------------------------------

// sirno:witness:invariant-split-completeness:begin
// sirno:witness:invariant-conservation:begin

/// Compute the per-share cent amounts from a share list and a total.
/// Returns a Vec<i64> of amounts indexed by position in shares.
pub fn split_shares(
    shares: &Vec<Share>,
    total_cents: i64,
    bill_id: u128,
) -> (result: Vec<i64>)
    requires
        split_shares_requires(shares_to_specs(shares@), total_cents),
    ensures
        spec::split_shares_ensures(shares_to_specs(shares@), total_cents, result@),
{
    let ghost spec_shares: Seq<ShareSpec> = shares_to_specs(shares@);

    // Reduce the fixed-width bill ID before converting to an array index.
    // This preserves the same cent allocation on 32- and 64-bit targets.
    assert(shares.len() > 0);
    assert(shares.len() <= i32::MAX as usize);
    let share_count: u128 = shares.len() as u128;
    #[allow(clippy::arithmetic_side_effects, reason = "the asserted share count is nonzero")]
    let remainder_recipient_idx: usize = (bill_id % share_count) as usize;
    assert(remainder_recipient_idx < shares.len());
    assert(remainder_recipient_idx <= usize::MAX - shares.len());

    // Sum weights.
    let mut tw: u64 = 0;
    let mut i: usize = 0;
    while i < shares.len()
        invariant
            i <= shares.len(),
            spec_shares == shares_to_specs(shares@),
            tw as int == total_weight(spec_shares.subrange(0, i as int)),
            tw as int <= total_weight(spec_shares),
            total_weight(spec_shares) <= i64::MAX as int,
        decreases shares.len() - i,
    {
        proof {
            total_weight_push(spec_shares.subrange(0, i as int), spec_shares[i as int]);
            assert(spec_shares.subrange(0, i as int).push(spec_shares[i as int])
                =~= spec_shares.subrange(0, (i + 1) as int));
            total_weight_partial_le(spec_shares, (i + 1) as int);
        }
        // sirno:witness:formal-verification:begin
        assert(i < shares.len());
        assert(tw as int + shares@[i as int].weight as int <= u64::MAX as int);
        #[allow(
            clippy::indexing_slicing,
            clippy::arithmetic_side_effects,
            reason = "Bounds and arithmetic safety proved by the preceding Verus assertions"
        )]
        {
            tw = tw + shares[i].weight as u64;
        }
        assert(i < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            i = i + 1;
        }
        // sirno:witness:formal-verification:end
    }
    proof {
        assert(spec_shares.subrange(0, spec_shares.len() as int) =~= spec_shares);
    }
    assert(tw > 0);
    assert(tw as int <= i64::MAX as int);

    // Compute floor amounts and track the running sum.
    let mut amounts: Vec<i64> = Vec::new();
    let mut assigned: i64 = 0;
    let mut k: usize = 0;
    while k < shares.len()
        invariant
            k <= shares.len(),
            amounts.len() == k,
            spec_shares == shares_to_specs(shares@),
            spec::seq_sum(amounts@) == assigned as int,
            assigned >= 0,
            assigned as int <= total_cents as int * k as int,
            tw > 0,
            tw as int <= i64::MAX as int,
            total_cents >= 0,
            total_cents <= i32::MAX as i64,
            shares.len() <= i32::MAX as usize,
            tw as int == total_weight(spec_shares),
            forall|j: int| 0 <= j < k as int ==> (
                amounts@[j] >= 0
                && amounts@[j] <= total_cents
                && amounts@[j] as int == (total_cents as int * spec_shares[j].weight as int) / (tw as int)
            ),
        decreases shares.len() - k,
    {
        // sirno:witness:formal-verification:begin
        assert(k < shares.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let w: i64 = shares[k].weight as i64;
        // sirno:witness:formal-verification:end
        assert(w >= 0);
        assert(total_cents as int * w as int <= i32::MAX as int * u32::MAX as int) by(nonlinear_arith)
            requires total_cents as int >= 0, total_cents as int <= i32::MAX as int,
                     w as int >= 0, w as int <= u32::MAX as int;
        // sirno:witness:formal-verification:begin
        assert(0 <= total_cents as int * w as int <= i64::MAX as int) by(nonlinear_arith)
            requires 0 <= total_cents <= i32::MAX as i64,
                     0 <= w <= u32::MAX as i64;
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        let product: i64 = total_cents * w;
        assert(tw as i64 > 0);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        let amount: i64 = product / tw as i64;
        // sirno:witness:formal-verification:end
        assert(amount >= 0);
        proof { total_weight_includes_each(spec_shares, k as int); }
        assert(w as int <= tw as int);
        assert(amount <= total_cents) by(nonlinear_arith)
            requires total_cents as int >= 0, w as int >= 0, w as int <= tw as int,
                     tw as int > 0,
                     amount as int == (total_cents as int * w as int) / (tw as int);
        assert(assigned as int + amount as int <= total_cents as int * (k as int + 1)) by(nonlinear_arith)
            requires assigned as int >= 0, assigned as int <= total_cents as int * k as int,
                     amount as int >= 0, amount as int <= total_cents as int;
        assert(total_cents as int * (k as int + 1) <= total_cents as int * shares.len() as int) by(nonlinear_arith)
            requires total_cents as int >= 0, k as int + 1 <= shares.len() as int;
        assert(total_cents as int * shares.len() as int <= i32::MAX as int * i32::MAX as int) by(nonlinear_arith)
            requires total_cents as int >= 0, total_cents as int <= i32::MAX as int,
                     shares.len() as int >= 0, shares.len() as int <= i32::MAX as int;
        proof { proof::seq_sum_push(amounts@, amount); }
        amounts.push(amount);
        // sirno:witness:formal-verification:begin
        assert(0 <= assigned as int + amount as int <= i64::MAX as int);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            assigned = assigned + amount;
        }
        assert(k < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            k = k + 1;
        }
        // sirno:witness:formal-verification:end
    }

    proof {
        proof::floor_sum_le_total(spec_shares, total_cents as int, tw as int);
        proof::floor_sum_remainder_lt_n(spec_shares, total_cents as int, tw as int);
        proof::floor_sum_eq_seq_sum(spec_shares, amounts@, total_cents as int, tw as int);
    }
    assert(assigned <= total_cents);
    // sirno:witness:formal-verification:begin
    assert(0 <= total_cents as int - assigned as int <= i64::MAX as int);
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Arithmetic safety proved by the preceding Verus assertion"
    )]
    let remainder: i64 = total_cents - assigned;
    // sirno:witness:formal-verification:end
    assert(remainder >= 0);
    assert((remainder as usize) < shares.len());
    let remainder_u: usize = remainder as usize;

    let ghost floor_amounts = amounts@;

    let mut r: usize = 0;
    while r < remainder_u
        invariant
            r <= remainder_u,
            remainder_u < shares.len(),
            amounts.len() == shares.len(),
            spec::seq_sum(amounts@) == assigned as int + r as int,
            shares.len() > 0,
            total_cents >= 0,
            total_cents <= i32::MAX as i64,
            assigned >= 0,
            remainder_recipient_idx + shares.len() <= usize::MAX,
            tw as int == total_weight(spec_shares),
            tw > 0,
            forall|j: int| 0 <= j < amounts@.len() ==> (
                amounts@[j] == floor_amounts[j]
                || amounts@[j] == floor_amounts[j] + 1
            ),
            forall|j: int| 0 <= j < amounts@.len() ==> (
                (forall|r2: int| 0 <= r2 < r as int ==>
                    #[trigger] ((remainder_recipient_idx as int + r2) % (shares.len() as int)) != j
                ) ==> amounts@[j] == floor_amounts[j]
            ),
            floor_amounts.len() == shares.len(),
            forall|j: int| 0 <= j < shares.len() ==> (
                #[trigger] floor_amounts[j] >= 0 && floor_amounts[j] <= total_cents
            ),
        decreases remainder_u - r,
    {
        assert(remainder_recipient_idx + r < remainder_recipient_idx + shares.len());
        // sirno:witness:formal-verification:begin
        assert(remainder_recipient_idx as int + r as int <= usize::MAX as int);
        assert(shares.len() > 0);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertions"
        )]
        let idx: usize = (remainder_recipient_idx + r) % shares.len();
        assert(idx < amounts.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        let old_val = amounts[idx];
        // sirno:witness:formal-verification:end

        proof {
            assert forall|r2: int| 0 <= r2 < r as int
                implies #[trigger] ((remainder_recipient_idx as int + r2) % (shares.len() as int))
                    != idx as int
            by {
                proof::mod_distinct(
                    remainder_recipient_idx as int, r2, r as int, shares.len() as int,
                );
            }
        }
        assert(old_val == floor_amounts[idx as int]);
        assert(old_val >= 0);
        proof {
            assert(floor_amounts[idx as int] <= total_cents);
        }

        // sirno:witness:formal-verification:begin
        assert(old_val < i64::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        let new_val = old_val + 1;
        // sirno:witness:formal-verification:end
        proof { proof::seq_sum_update(amounts@, idx as int, new_val); }
        amounts.set(idx, new_val);
        // sirno:witness:formal-verification:begin
        assert(r < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            r = r + 1;
        }
        // sirno:witness:formal-verification:end
    }

    assert(spec::seq_sum(amounts@) == total_cents as int);
    assert(amounts@.len() == shares.len());
    assert(forall|j: int| 0 <= j < amounts@.len() ==> (
        amounts@[j] == floor_amounts[j]
        || amounts@[j] == floor_amounts[j] + 1
    ));
    proof {
        assert forall|j: int| 0 <= j < amounts@.len()
            implies #[trigger] (amounts@[j] as int) >= spec::floor_amount(spec_shares, total_cents as int, j)
                && amounts@[j] as int <= spec::floor_amount(spec_shares, total_cents as int, j) + 1
        by {
            assert(floor_amounts[j] as int
                == (total_cents as int * spec_shares[j].weight as int) / (tw as int));
            assert(spec::floor_amount(spec_shares, total_cents as int, j)
                == (total_cents as int * spec_shares[j].weight as int) / total_weight(spec_shares));
        }
        proof::seq_sum_le_each(amounts@, total_cents);
    }
    amounts
}

// sirno:witness:invariant-conservation:end
// sirno:witness:invariant-split-completeness:end

// ---------------------------------------------------------------------------
// Settlement pipeline
// ---------------------------------------------------------------------------

// sirno:witness:formal-invariants:begin

/// Full settlement pipeline: filter effective bills → split → accumulate → settle.
/// Takes a LedgerState and derives remainder positions from its bill IDs.
pub fn compute_settlement(
    ledger: &LedgerState,
) -> (transactions: Vec<Transaction>)
    requires
        spec::compute_settlement_requires(ledger@),
    ensures
        spec::compute_settlement_ensures(transactions_to_specs(transactions@)),
        // Empty ledger produces no transactions.
        ledger@.bills.len() == 0 ==> transactions@.len() == 0,
{
    // Step 1: Filter effective bills.
    // Bridge: prev-ref existence needed by filter_effective_indices.
    proof {
        assert forall|i: int, k: int| #![trigger ledger.bills@[i].prev@[k]]
            0 <= i < ledger.bills.len()
            && 0 <= k < ledger.bills@[i].prev.len()
            implies exists|j: int| 0 <= j < ledger.bills.len()
                && (#[trigger] ledger.bills@[j]).id == ledger.bills@[i].prev@[k]
        by {
            ledger_bill_at(*ledger, i);
            bill_bridge(ledger.bills@[i]);
            let target = ledger.bills@[i].prev@[k];
            let j = choose|j: int| 0 <= j < ledger@.bills.len()
                && ledger@.bills[j].id == target;
            ledger_bill_at(*ledger, j);
        }

        // Bridge: bill_ids_unique at exec level.
        assert forall|i: int, j: int|
            0 <= i < ledger.bills.len() && 0 <= j < ledger.bills.len() && i != j
            implies (#[trigger] ledger.bills@[i]).id != (#[trigger] ledger.bills@[j]).id
        by {
            ledger_bill_at(*ledger, i);
            ledger_bill_at(*ledger, j);
            assert(ledger.bills@[i].id == ledger@.bills[i].id);
            assert(ledger.bills@[j].id == ledger@.bills[j].id);
        }

        // Bridge: no_self_prev at exec level.
        assert forall|i: int, k: int| #![trigger ledger.bills@[i].prev@[k]]
            0 <= i < ledger.bills.len()
            && 0 <= k < ledger.bills@[i].prev.len()
            implies ledger.bills@[i].prev@[k] != ledger.bills@[i].id
        by {
            ledger_bill_at(*ledger, i);
            bill_bridge(ledger.bills@[i]);
            assert(ledger.bills@[i].prev@[k] == ledger@.bills[i].prev[k]);
            assert(ledger.bills@[i].id == ledger@.bills[i].id);
        }
    }
    let effective_indices = effective::filter_effective_indices(&ledger.bills);

    // Step 2: Accumulate balances from effective bills.
    let balances = compute_balances(ledger, &effective_indices);

    // Step 3: Build user_id vector for greedy matching.
    let mut user_ids: Vec<u128> = Vec::new();
    let mut u: usize = 0;
    while u < ledger.users.len()
        invariant
            u <= ledger.users.len(),
            user_ids.len() == u,
        decreases ledger.users.len() - u,
    {
        // sirno:witness:formal-verification:begin
        assert(u < ledger.users.len());
        #[allow(clippy::indexing_slicing, reason = "Bounds proved by the preceding Verus assertion")]
        {
            user_ids.push(ledger.users[u].user_id);
        }
        assert(u < usize::MAX);
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "Arithmetic safety proved by the preceding Verus assertion"
        )]
        {
            u = u + 1;
        }
        // sirno:witness:formal-verification:end
    }

    // Step 4: Greedy matching.
    let transactions = compute_from_balances(&user_ids, &balances);

    proof {
        // transaction_sum >= 0 because transaction_sum == positive_sum(balances) >= 0.
        proof::positive_sum_nonneg(balances@);
        // Empty ledger ⟹ no effective bills ⟹ all balances zero ⟹ positive_sum == 0
        // ⟹ transaction_sum == 0 ⟹ no transactions (since all amounts positive).
        if ledger@.bills.len() == 0 {
            // effective_indices.len() <= ledger.bills.len() == 0
            assert(effective_indices@.len() == 0);
            // positive_sum == 0, transaction_sum == positive_sum == 0
            proof::no_transactions_if_sum_zero(transactions_to_specs(transactions@));
        }
    }

    transactions
}

// sirno:witness:formal-invariants:end

}
