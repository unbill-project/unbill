// Settlement algorithm: who owes whom after applying all bills.
// See unbill-docs/settlement.md for the two-step algorithm.

use crate::model::{BillId, Currency, Ledger, UserId};

// sirno:witness:settlement:begin
/// A single suggested settlement transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    pub from_user_id: UserId,
    pub to_user_id: UserId,
    pub amount_cents: i64,
}

/// The result of computing settlement.
#[derive(Clone, Debug)]
pub struct Settlement {
    pub currency: Currency,
    pub transactions: Vec<Transaction>,
}

/// The per-user cent amounts for both sides of a single bill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BillSplit {
    /// How much each payer is credited.
    pub payer_amounts: Vec<(UserId, i64)>,
    /// How much each payee owes.
    pub payee_amounts: Vec<(UserId, i64)>,
}
// sirno:witness:settlement:end

/// Calculate the exact cent amounts for each payer and payee of a bill.
///
/// Uses the bill's own ID to choose who receives rounding cents, so the
/// result is identical to what `compute_settlement` derives for the same bill.
/// Callers must satisfy the verified splitter's numerical preconditions.
/// [`crate::service::UnbillConsole::calculate_bill_split`] validates those inputs.
// sirno:witness:settlement:begin
pub fn calculate_bill_split(
    payers: &[crate::model::Share],
    payees: &[crate::model::Share],
    total_cents: i64,
    bill_id: BillId,
) -> BillSplit {
    BillSplit {
        payer_amounts: split_shares(payers, total_cents, bill_id),
        payee_amounts: split_shares(payees, total_cents, bill_id),
    }
}

/// Compute settlement for a single ledger.
///
/// Delegates the entire pipeline (filter effective bills → split shares →
/// accumulate balances → greedy matching) to the formally verified
/// `compute_settlement` in `unbill-console-verified`.
pub fn compute_settlement(ledger: &Ledger) -> Settlement {
    let model = unbill_model::verified_bridge::ledger_to_model(ledger);
    let verified_txns = unbill_console_verified::settlement::exec::compute_settlement(&model);
    Settlement {
        currency: ledger.currency,
        transactions: verified_txns
            .into_iter()
            .map(|t| Transaction {
                from_user_id: UserId::from_u128(t.from_user_id),
                to_user_id: UserId::from_u128(t.to_user_id),
                amount_cents: t.amount_cents,
            })
            .collect(),
    }
}

/// Compute the per-user cent amounts from a share list and a total.
///
/// Each user receives `floor((abs(total_cents) × share_weight) / total_weight)`.
/// The rounding remainder is distributed one cent at a time to consecutive
/// users starting at `bill_id mod len(shares)`, making the result deterministic
/// across 32- and 64-bit peers for the same bill.
///
/// A refund negates the rounded allocations, including the remainder cents.
pub fn split_shares(
    shares: &[crate::model::Share],
    total_cents: i64,
    bill_id: BillId,
) -> Vec<(UserId, i64)> {
    if shares.is_empty() {
        return vec![];
    }
    if shares.iter().all(|share| share.shares == 0) {
        return shares.iter().map(|s| (s.user_id, 0)).collect();
    }

    // Map production Share → model Share for the verified function.
    let model_shares: Vec<unbill_console_verified::Share> = shares
        .iter()
        .map(|s| unbill_console_verified::Share {
            user_id: s.user_id.to_u128(),
            weight: s.shares,
        })
        .collect();
    let verified_amounts = unbill_console_verified::settlement::exec::split_shares(
        &model_shares,
        total_cents.abs(),
        bill_id.to_u128(),
    );

    // Pair amounts with user_ids by position.
    verified_amounts
        .into_iter()
        .zip(shares)
        .map(|(amount, share)| {
            #[allow(
                clippy::arithmetic_side_effects,
                reason = "The verified splitter bounds allocations between zero and i32::MAX"
            )]
            let signed = if total_cents < 0 { -amount } else { amount };
            (share.user_id, signed)
        })
        .collect()
}
// sirno:witness:settlement:end

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::model::{Bill, BillId, LedgerId, NodeId, Share, Timestamp, User, UserId};

    fn device() -> NodeId {
        NodeId::from_seed(1)
    }

    fn uid(n: u128) -> UserId {
        UserId::from_u128(n)
    }

    fn bid(n: u128) -> BillId {
        BillId::from_u128(n)
    }

    fn lid(n: u128) -> LedgerId {
        LedgerId::from_u128(n)
    }

    fn alice() -> UserId {
        uid(1)
    }
    fn bob() -> UserId {
        uid(2)
    }
    fn carol() -> UserId {
        uid(3)
    }

    fn user(id: UserId) -> User {
        User {
            user_id: id,
            display_name: String::new(),
            archived: false,
            added_at: Timestamp::from_millis(0),
        }
    }

    fn make_ledger(users: Vec<User>, bills: Vec<Bill>) -> Ledger {
        Ledger {
            ledger_id: lid(999),
            schema_version: 1,
            name: String::new(),
            currency: Currency::from_code("USD").unwrap(),
            created_at: Timestamp::from_millis(0),
            users,
            bills,
            devices: vec![],
        }
    }

    fn equal_bill(id: u128, payer: UserId, amount_cents: i64, payee_users: &[UserId]) -> Bill {
        Bill {
            id: bid(id),
            amount_cents,
            description: String::new(),
            payers: vec![Share {
                user_id: payer,
                shares: 1,
            }],
            payees: payee_users
                .iter()
                .map(|&u| Share {
                    user_id: u,
                    shares: 1,
                })
                .collect(),
            prev: vec![],
            created_at: Timestamp::from_millis(0),
            created_by_device: device(),
        }
    }

    // --- split_shares ---

    #[test]
    fn test_split_exact_division_no_remainder() {
        // $3.00 split 3 ways: each gets exactly $1.00, no remainder.
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 1,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
            Share {
                user_id: carol(),
                shares: 1,
            },
        ];
        let amounts = split_shares(&shares, 300, bid(1));
        let total: i64 = amounts.iter().map(|(_, c)| c).sum();
        assert_eq!(total, 300);
        for (_, cents) in &amounts {
            assert_eq!(*cents, 100);
        }
    }

    #[test]
    fn test_split_remainder_assigned_to_single_user() {
        // $10.00 split 3 ways: floor gives 333 each (sum 999), remainder 1 goes to exactly one user.
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 1,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
            Share {
                user_id: carol(),
                shares: 1,
            },
        ];
        let amounts = split_shares(&shares, 1000, bid(1));
        let total: i64 = amounts.iter().map(|(_, c)| c).sum();
        assert_eq!(total, 1000);
        let high_count = amounts.iter().filter(|(_, c)| *c == 334).count();
        let low_count = amounts.iter().filter(|(_, c)| *c == 333).count();
        assert_eq!(
            high_count, 1,
            "exactly one user should receive the remainder"
        );
        assert_eq!(low_count, 2);
    }

    #[test]
    fn test_full_bill_id_controls_rounding_in_preview_and_settlement() {
        // 2^64 has zero low 64 bits but selects the second participant mod 3.
        // A platform-sized cast before taking the modulo would select Alice.
        let bill_id = 1u128 << 64;
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 1,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
            Share {
                user_id: carol(),
                shares: 1,
            },
        ];
        assert_eq!(
            split_shares(&shares, 1000, bid(bill_id)),
            vec![(alice(), 333), (bob(), 334), (carol(), 333)]
        );

        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![equal_bill(
                bill_id,
                alice(),
                1000,
                &[alice(), bob(), carol()],
            )],
        );
        let transactions = compute_settlement(&ledger).transactions;
        assert_eq!(transactions.len(), 2);
        assert!(transactions.iter().any(|t| {
            t.from_user_id == bob() && t.to_user_id == alice() && t.amount_cents == 334
        }));
        assert!(transactions.iter().any(|t| {
            t.from_user_id == carol() && t.to_user_id == alice() && t.amount_cents == 333
        }));
    }

    #[test]
    fn test_split_is_deterministic() {
        // Same bill ID always produces the same recipient for the remainder.
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 1,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
            Share {
                user_id: carol(),
                shares: 1,
            },
        ];
        let first = split_shares(&shares, 1000, bid(42));
        let second = split_shares(&shares, 1000, bid(42));
        assert_eq!(first, second);
    }

    #[test]
    fn test_split_different_bill_ids_may_pick_different_recipients() {
        // Different bill IDs should not always assign the remainder to the same user.
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 1,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
            Share {
                user_id: carol(),
                shares: 1,
            },
        ];
        let recipients: Vec<UserId> = (0u128..20)
            .map(|n| {
                let amounts = split_shares(&shares, 1000, bid(n));
                amounts.into_iter().find(|(_, c)| *c == 334).unwrap().0
            })
            .collect();
        let unique: std::collections::HashSet<_> = recipients.iter().collect();
        assert!(
            unique.len() > 1,
            "remainder should not always go to the same user"
        );
    }

    #[test]
    fn test_split_proportional_weights() {
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 2,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
        ];
        let amounts = split_shares(&shares, 300, bid(1));
        let a = amounts.iter().find(|(id, _)| *id == alice()).unwrap().1;
        let b = amounts.iter().find(|(id, _)| *id == bob()).unwrap().1;
        assert_eq!(a, 200);
        assert_eq!(b, 100);
        assert_eq!(a + b, 300);
    }

    #[test]
    fn test_split_zero_shares_list() {
        let amounts = split_shares(&[], 1000, bid(1));
        assert!(amounts.is_empty());
    }

    #[test]
    fn split_accepts_weights_whose_sum_exceeds_u32() {
        let shares = vec![
            Share {
                user_id: alice(),
                shares: u32::MAX,
            },
            Share {
                user_id: bob(),
                shares: u32::MAX,
            },
        ];
        let amounts = split_shares(&shares, i64::from(i32::MAX), bid(u128::MAX));

        assert_eq!(
            amounts.iter().map(|(_, cents)| cents).sum::<i64>(),
            i64::from(i32::MAX)
        );
        assert!(
            amounts
                .iter()
                .all(|(_, cents)| *cents == 1_073_741_823 || *cents == 1_073_741_824)
        );
        assert_eq!(
            amounts
                .iter()
                .map(|(user_id, _)| *user_id)
                .collect::<Vec<_>>(),
            vec![alice(), bob()]
        );
    }

    // --- compute_settlement ---

    fn net_transfer_balances(ledger: &Ledger) -> HashMap<UserId, i64> {
        let s = compute_settlement(ledger);
        let mut bal: HashMap<UserId, i64> = ledger.users.iter().map(|u| (u.user_id, 0)).collect();
        for t in &s.transactions {
            *bal.entry(t.from_user_id).or_default() -= t.amount_cents;
            *bal.entry(t.to_user_id).or_default() += t.amount_cents;
        }
        bal
    }

    #[test]
    fn test_settlement_balances_to_zero() {
        // Alice paid $90 for all three; each owes $30. Net: alice +60, bob -30, carol -30.
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![equal_bill(1, alice(), 9000, &[alice(), bob(), carol()])],
        );
        let s = compute_settlement(&ledger);
        let total_to_alice: i64 = s
            .transactions
            .iter()
            .filter(|t| t.to_user_id == alice())
            .map(|t| t.amount_cents)
            .sum();
        assert_eq!(total_to_alice, 6000);
        assert!(s.transactions.iter().all(|t| t.amount_cents > 0));
    }

    #[test]
    fn test_settlement_net_sum_zero() {
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![
                equal_bill(1, alice(), 6000, &[alice(), bob(), carol()]),
                equal_bill(2, bob(), 3000, &[alice(), bob()]),
            ],
        );
        let net = net_transfer_balances(&ledger);
        let sum: i64 = net.values().sum();
        assert_eq!(sum, 0);
    }

    #[test]
    fn test_settlement_at_most_n_minus_one_transactions() {
        let uids: Vec<UserId> = (0..5u128).map(uid).collect();
        let users: Vec<User> = uids.iter().map(|&id| user(id)).collect();
        let bill = equal_bill(1, uids[0], 5000, &uids);
        let ledger = make_ledger(users.clone(), vec![bill]);
        let s = compute_settlement(&ledger);
        assert!(
            s.transactions.len() < users.len(),
            "got {} transactions for {} users",
            s.transactions.len(),
            users.len()
        );
    }

    #[test]
    fn test_settlement_already_settled() {
        let ledger = make_ledger(
            vec![user(alice()), user(bob())],
            vec![
                equal_bill(1, alice(), 3000, &[alice(), bob()]),
                equal_bill(2, bob(), 3000, &[alice(), bob()]),
            ],
        );
        let s = compute_settlement(&ledger);
        assert!(s.transactions.is_empty());
    }

    #[test]
    fn test_settlement_is_deterministic() {
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![
                equal_bill(1, alice(), 6000, &[alice(), bob(), carol()]),
                equal_bill(2, bob(), 4000, &[alice(), bob(), carol()]),
            ],
        );
        let first = compute_settlement(&ledger);
        let second = compute_settlement(&ledger);
        assert_eq!(first.transactions, second.transactions);
    }

    #[test]
    fn test_settlement_ignores_superseded_bills() {
        // Bill 2 supersedes bill 1. Only bill 2 should be counted.
        let bill1 = equal_bill(1, alice(), 9000, &[alice(), bob(), carol()]);
        let mut bill2 = equal_bill(2, alice(), 6000, &[alice(), bob()]);
        bill2.prev = vec![bid(1)];
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![bill1, bill2],
        );
        let s = compute_settlement(&ledger);
        // Only bill2 counts: alice paid $60 for alice+bob, each owes $30. Net: alice +30, bob -30.
        let total_to_alice: i64 = s
            .transactions
            .iter()
            .filter(|t| t.to_user_id == alice())
            .map(|t| t.amount_cents)
            .sum();
        assert_eq!(total_to_alice, 3000);
    }

    // --- bridge: verified pipeline produces correct results ---

    #[test]
    fn test_bridge_empty_ledger_no_transactions() {
        let ledger = make_ledger(vec![user(alice()), user(bob())], vec![]);
        let s = compute_settlement(&ledger);
        assert!(s.transactions.is_empty());
    }

    #[test]
    fn test_bridge_all_transactions_positive() {
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![
                equal_bill(1, alice(), 9000, &[alice(), bob(), carol()]),
                equal_bill(2, bob(), 3000, &[alice(), carol()]),
            ],
        );
        let s = compute_settlement(&ledger);
        for t in &s.transactions {
            assert!(t.amount_cents > 0, "transaction amount must be positive");
        }
    }

    #[test]
    fn test_bridge_transaction_user_ids_from_ledger() {
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![equal_bill(1, alice(), 6000, &[alice(), bob(), carol()])],
        );
        let s = compute_settlement(&ledger);
        let user_ids: std::collections::HashSet<UserId> =
            ledger.users.iter().map(|u| u.user_id).collect();
        for t in &s.transactions {
            assert!(
                user_ids.contains(&t.from_user_id),
                "from_user_id {:?} not in ledger",
                t.from_user_id
            );
            assert!(
                user_ids.contains(&t.to_user_id),
                "to_user_id {:?} not in ledger",
                t.to_user_id
            );
        }
    }

    #[test]
    fn test_bridge_settlement_conserves_net_zero() {
        // Net transfers across all users must sum to zero.
        let ledger = make_ledger(
            vec![user(alice()), user(bob()), user(carol())],
            vec![
                equal_bill(1, alice(), 9000, &[alice(), bob(), carol()]),
                equal_bill(2, bob(), 6000, &[bob(), carol()]),
            ],
        );
        let net = net_transfer_balances(&ledger);
        let sum: i64 = net.values().sum();
        assert_eq!(sum, 0, "net transfers must sum to zero");
    }

    #[test]
    fn test_bridge_split_shares_conservation() {
        // Bridge split_shares must conserve the total across any weight distribution.
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 3,
            },
            Share {
                user_id: bob(),
                shares: 2,
            },
            Share {
                user_id: carol(),
                shares: 1,
            },
        ];
        for total in [1, 100, 999, 1000, 9999, 100_000] {
            let amounts = split_shares(&shares, total, bid(42));
            let sum: i64 = amounts.iter().map(|(_, c)| c).sum();
            assert_eq!(sum, total, "conservation violated for total={total}");
            let refund = split_shares(&shares, -total, bid(42));
            let reversed: Vec<_> = amounts.iter().map(|(id, cents)| (*id, -cents)).collect();
            assert_eq!(refund, reversed, "refund rounding for total={total}");
            assert!(amounts.iter().all(|(_, cents)| *cents >= 0));
        }
    }

    #[test]
    fn test_bridge_split_shares_user_id_preservation() {
        // Bridge must map verified amounts back to the correct user_ids.
        let shares = vec![
            Share {
                user_id: alice(),
                shares: 1,
            },
            Share {
                user_id: bob(),
                shares: 1,
            },
        ];
        let amounts = split_shares(&shares, 100, bid(1));
        assert_eq!(amounts.len(), 2);
        assert_eq!(amounts[0].0, alice());
        assert_eq!(amounts[1].0, bob());
    }

    #[test]
    fn test_bridge_idempotent_settlement() {
        // If balances are already even, settlement should produce nothing.
        // Alice pays $50 for alice+bob, bob pays $50 for alice+bob → net zero.
        let ledger = make_ledger(
            vec![user(alice()), user(bob())],
            vec![
                equal_bill(1, alice(), 5000, &[alice(), bob()]),
                equal_bill(2, bob(), 5000, &[alice(), bob()]),
            ],
        );
        let s = compute_settlement(&ledger);
        assert!(
            s.transactions.is_empty(),
            "balanced ledger should have no transactions"
        );
    }
}
