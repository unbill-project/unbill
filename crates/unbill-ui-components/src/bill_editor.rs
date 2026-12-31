use std::collections::HashMap;

use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use unbill_model::{format_cents, validation};

use crate::button::{ButtonTone, IconButton, IconButtonKind, TagPill};
use crate::input::ArithmeticInput;
use crate::layout::{FieldBlock, ScreenFrame, SectionCard};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShareMode {
    Equal,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillEditorUser {
    pub user_id: String,
    pub display_name: String,
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillShareDraft {
    pub user_id: String,
    pub display_name: String,
    pub archived: bool,
    pub included: bool,
    pub shares: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillShareInput {
    pub user_id: String,
    pub shares: u32,
}

// sirno:witness:ui-components:begin
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillSplitRequest {
    pub bill_id: String,
    pub amount_cents: i64,
    pub payers: Vec<BillShareInput>,
    pub payees: Vec<BillShareInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillShareAmount {
    pub user_id: String,
    pub amount_cents: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillSplit {
    pub payer_amounts: Vec<BillShareAmount>,
    pub payee_amounts: Vec<BillShareAmount>,
}
// sirno:witness:ui-components:end

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillEditorExistingBill {
    pub id: String,
    pub amount_cents: i64,
    pub description: String,
    pub payers: Vec<BillShareInput>,
    pub payees: Vec<BillShareInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillEditorSeed {
    pub currency: String,
    pub prev_bill_id: Option<String>,
    pub description: String,
    pub payer_mode: ShareMode,
    pub payer_rows: Vec<BillShareDraft>,
    pub amount_text: String,
    pub share_mode: ShareMode,
    pub share_rows: Vec<BillShareDraft>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillSaveRequest {
    pub prev_bill_id: Option<String>,
    pub description: String,
    pub payers: Vec<BillShareInput>,
    pub amount_cents: i64,
    pub shares: Vec<BillShareInput>,
}

pub fn new_bill_seed(currency: String, users: &[BillEditorUser]) -> BillEditorSeed {
    let first_payer = users.iter().position(|user| !user.archived);
    BillEditorSeed {
        currency,
        prev_bill_id: None,
        description: String::new(),
        payer_mode: ShareMode::Equal,
        payer_rows: users
            .iter()
            .enumerate()
            .map(|(i, user)| BillShareDraft {
                user_id: user.user_id.clone(),
                display_name: user.display_name.clone(),
                archived: user.archived,
                included: first_payer == Some(i),
                shares: "1".to_owned(),
            })
            .collect(),
        amount_text: String::new(),
        share_mode: ShareMode::Equal,
        share_rows: users
            .iter()
            .map(|user| BillShareDraft {
                user_id: user.user_id.clone(),
                display_name: user.display_name.clone(),
                archived: user.archived,
                included: !user.archived,
                shares: "1".to_owned(),
            })
            .collect(),
    }
}

pub fn amend_bill_seed(
    bill: &BillEditorExistingBill,
    currency: String,
    users: &[BillEditorUser],
) -> BillEditorSeed {
    let payers_by_user = bill
        .payers
        .iter()
        .map(|share| (share.user_id.clone(), share.shares))
        .collect::<HashMap<_, _>>();
    let payees_by_user = bill
        .payees
        .iter()
        .map(|share| (share.user_id.clone(), share.shares))
        .collect::<HashMap<_, _>>();

    let payer_mode = if payers_by_user.values().all(|&s| s == 1) {
        ShareMode::Equal
    } else {
        ShareMode::Custom
    };
    let share_mode = if payees_by_user.values().all(|&s| s == 1) {
        ShareMode::Equal
    } else {
        ShareMode::Custom
    };

    BillEditorSeed {
        currency,
        prev_bill_id: Some(bill.id.clone()),
        description: bill.description.clone(),
        payer_mode,
        payer_rows: users
            .iter()
            .map(|user| BillShareDraft {
                user_id: user.user_id.clone(),
                display_name: user.display_name.clone(),
                archived: user.archived,
                included: payers_by_user.contains_key(&user.user_id),
                shares: payers_by_user
                    .get(&user.user_id)
                    .copied()
                    .unwrap_or(1)
                    .to_string(),
            })
            .collect(),
        amount_text: format_cents(bill.amount_cents),
        share_mode,
        share_rows: users
            .iter()
            .map(|user| BillShareDraft {
                user_id: user.user_id.clone(),
                display_name: user.display_name.clone(),
                archived: user.archived,
                included: payees_by_user.contains_key(&user.user_id),
                shares: payees_by_user
                    .get(&user.user_id)
                    .copied()
                    .unwrap_or(1)
                    .to_string(),
            })
            .collect(),
    }
}

pub use unbill_model::validation::parse_bill_amount_text as parse_amount_text;

fn selected_shares(
    rows: &[BillShareDraft],
    mode: ShareMode,
    role: &str,
) -> Result<Vec<BillShareInput>, String> {
    let selected = rows
        .iter()
        .filter(|row| row.included)
        .map(|row| {
            let shares = match mode {
                ShareMode::Equal => 1,
                ShareMode::Custom => validation::parse_share_weight_text(&row.shares)?,
            };
            Ok(BillShareInput {
                user_id: row.user_id.clone(),
                shares,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    if selected.is_empty() {
        return Err(format!("Select at least one {role} before saving."));
    }
    Ok(selected)
}

pub fn build_bill_save_request(
    prev_bill_id: Option<String>,
    description: String,
    payer_mode: ShareMode,
    payer_rows: &[BillShareDraft],
    amount_text: &str,
    share_mode: ShareMode,
    share_rows: &[BillShareDraft],
) -> Result<BillSaveRequest, String> {
    let amount_cents = parse_amount_text(amount_text)?;
    validation::bill_description(&description)?;

    let payers = selected_shares(payer_rows, payer_mode, "payer")?;
    let shares = selected_shares(share_rows, share_mode, "payee")?;

    Ok(BillSaveRequest {
        prev_bill_id,
        description,
        payers,
        amount_cents,
        shares,
    })
}

#[component]
fn ShareSection(
    title: &'static str,
    currency: String,
    mode: RwSignal<ShareMode>,
    rows: RwSignal<Vec<BillShareDraft>>,
    amounts: Memo<Option<Vec<BillShareAmount>>>,
) -> impl IntoView {
    // The participants are fixed for this draft. Keep each input mounted while
    // its text changes so typing a multi-term expression retains focus.
    let participants = rows.get_untracked();
    let archived_count = participants.iter().filter(|row| row.archived).count();
    let render_rows = |archived| {
        participants.iter().enumerate()
            .filter(|(_, row)| row.archived == archived)
            .map(|(index, row)| {
                let user_id = row.user_id.clone();
                let name = row.display_name.clone();
                let label = format!("{name} shares");
                let currency = currency.clone();
                let included = move || rows.with(|items| items.get(index).is_some_and(|r| r.included));
                let weight = Signal::derive(move || rows.with(|items| {
                    items.get(index).map(|r| r.shares.clone()).unwrap_or_default()
                }));
                let set_weight = Callback::new(move |value| rows.update(|items| {
                    if let Some(item) = items.get_mut(index) {
                        item.shares = value;
                    }
                }));
                let preview = move || amounts.with(|values| {
                    let Some(values) = values else { return "—".to_owned() };
                    let cents = values.iter().find(|a| a.user_id == user_id)
                        .map_or(0, |a| a.amount_cents);
                    format_money(cents, &currency)
                });
                view! {
                    <div class="share-row">
                        <label class="share-toggle">
                            <input
                                type="checkbox"
                                prop:checked=included
                                on:change=move |event| rows.update(|items| {
                                    if let Some(item) = items.get_mut(index) {
                                        item.included = event_target_checked(&event);
                                    }
                                })
                            />
                            <span>{name}</span>
                        </label>
                        <div class="share-side">
                            <Show when=move || mode.get() == ShareMode::Custom
                                fallback=|| view! { <TagPill label="1 share".to_owned() active=true /> }
                            >
                                <ArithmeticInput class="share-input" label=label.clone()
                                    value=weight on_change=set_weight placeholder="1+2" />
                            </Show>
                            <span class="share-amount">{preview}</span>
                        </div>
                    </div>
                }
            }).collect_view()
    };
    let active = render_rows(false);
    let archived = render_rows(true);
    view! {
        <SectionCard title=title.to_owned()>
            <div class="stack-gap">
                <div class="chip-row">
                    {[(ShareMode::Equal, "Equal split"), (ShareMode::Custom, "Custom shares")]
                        .into_iter().map(|(choice, label)| view! {
                            <button type="button" class="tag-pill"
                                class:tag-pill-active=move || mode.get() == choice
                                on:click=move |_| mode.set(choice)
                            >{label}</button>
                        }).collect_view()}
                </div>
                <div>{active}</div>
                <details hidden=archived_count == 0>
                    <summary>{format!("Archived ({archived_count})")}</summary>
                    {archived}
                </details>
            </div>
        </SectionCard>
    }
}

#[component]
pub fn BillEditorPage<F, Fut>(
    title: String,
    currency: String,
    seed: BillEditorSeed,
    #[prop(optional)] show_back: bool,
    on_back: Callback<()>,
    on_save: Callback<BillSaveRequest>,
    calculate_bill_split: F,
) -> impl IntoView
where
    F: Fn(BillSplitRequest) -> Fut + Copy + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<BillSplit, String>> + 'static,
{
    let prev_bill_id = seed.prev_bill_id.clone();
    let description = RwSignal::new(seed.description);
    let amount_text = RwSignal::new(seed.amount_text);
    let payer_mode = RwSignal::new(seed.payer_mode);
    let payer_rows = RwSignal::new(seed.payer_rows);
    let share_mode = RwSignal::new(seed.share_mode);
    let share_rows = RwSignal::new(seed.share_rows);
    let show_save_errors = RwSignal::new(false);
    let currency_field_value = currency.clone();

    // sirno:witness:ui-components:begin
    // Saving assigns a fresh ID; this seed only keeps draft rounding stable.
    let split_bill_id = prev_bill_id
        .clone()
        .unwrap_or_else(|| "00000000000000000000000000".to_owned());
    let split_request = Memo::new(move |_| {
        let amount = amount_text.get();
        build_bill_save_request(
            None,
            "Preview".to_owned(),
            payer_mode.get(),
            &payer_rows.get(),
            if amount.trim().is_empty() {
                "0"
            } else {
                &amount
            },
            share_mode.get(),
            &share_rows.get(),
        )
        .map(|request| BillSplitRequest {
            bill_id: split_bill_id.clone(),
            amount_cents: request.amount_cents,
            payers: request.payers,
            payees: request.shares,
        })
    });
    let split_resource = LocalResource::new(move || {
        let request = split_request.get();
        async move {
            let result = match request.clone() {
                Ok(request) => calculate_bill_split(request).await,
                Err(error) => Err(error),
            };
            (request, result)
        }
    });
    let current_split = move || {
        split_resource
            .get()
            .filter(|(request, _)| *request == split_request.get())
            .map(|(_, result)| result)
    };
    // sirno:witness:ui-components:end

    let save_request = Memo::new(move |_| {
        build_bill_save_request(
            prev_bill_id.clone(),
            description.get(),
            payer_mode.get(),
            &payer_rows.get(),
            &amount_text.get(),
            share_mode.get(),
            &share_rows.get(),
        )
    });
    let save_click = move |_| match save_request.get_untracked() {
        Ok(request) => on_save.run(request),
        Err(_) => show_save_errors.set(true),
    };

    view! {
        <ScreenFrame
            header={view! {
                <div class="screen-leading">
                    {show_back.then(|| view! { <IconButton kind=IconButtonKind::Back on_press=Callback::new(move |_| on_back.run(())) /> })}
                </div>
                <div class="screen-copy">
                    <h2 class="screen-title">{title}</h2>
                    <p class="screen-subtitle">"Bill details"</p>
                </div>
                <div class="screen-trailing">
                    <IconButton kind=IconButtonKind::Save tone=ButtonTone::Secondary on_press=Callback::new(save_click) />
                </div>
            }.into_any()}
        >
            <div class="stack-gap">
                <SectionCard
                    title="Core fields".to_owned()
                >
                    <div class="stack-gap">
                        <FieldBlock label="Description".to_owned()>
                            <input
                                class="ui-input"
                                prop:value=move || description.get()
                                on:input=move |event| description.set(event_target_value(&event))
                            />
                        </FieldBlock>

                        <div class="field-grid">
                            <FieldBlock label="Amount".to_owned()>
                                <ArithmeticInput
                                    label="Amount"
                                    value=amount_text
                                    placeholder="12.50 - 2"
                                    on_change=Callback::new(move |value| amount_text.set(value))
                                />
                            </FieldBlock>
                            <FieldBlock label="Currency".to_owned()>
                                <input class="ui-input" value=currency_field_value.clone() readonly />
                            </FieldBlock>
                        </div>
                    </div>
                </SectionCard>

                <ShareSection
                    title="Who paid"
                    currency=currency.clone()
                    mode=payer_mode
                    rows=payer_rows
                    amounts=Memo::new(move |_| current_split().and_then(Result::ok).map(|s| s.payer_amounts))
                />
                <ShareSection
                    title="Share split"
                    currency=currency.clone()
                    mode=share_mode
                    rows=share_rows
                    amounts=Memo::new(move |_| current_split().and_then(Result::ok).map(|s| s.payee_amounts))
                />

                {move || {
                    let error = if show_save_errors.get() { save_request.get().err() } else { None };
                    error.or_else(|| current_split().and_then(Result::err))
                        .map(|error| view! { <p class="form-error">{error}</p> }.into_any())
                }}
            </div>
        </ScreenFrame>
    }
}

fn format_money(amount_cents: i64, currency: &str) -> String {
    let sign = if amount_cents < 0 { "-" } else { "" };
    let absolute = amount_cents.unsigned_abs();
    format!("{sign}{currency} {}.{:02}", absolute / 100, absolute % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(user_id: &str, display_name: &str) -> BillEditorUser {
        BillEditorUser {
            user_id: user_id.to_owned(),
            display_name: display_name.to_owned(),
            archived: false,
        }
    }

    fn bill_share_draft(user_id: &str, included: bool, shares: &str) -> BillShareDraft {
        BillShareDraft {
            user_id: user_id.to_owned(),
            display_name: user_id.to_owned(),
            archived: false,
            included,
            shares: shares.to_owned(),
        }
    }

    #[test]
    fn archived_users_are_available_but_not_selected_for_new_bills() {
        let mut archived = user("alice", "Alice");
        archived.archived = true;
        let users = vec![archived, user("bob", "Bob")];
        let seed = new_bill_seed("USD".into(), &users);
        assert_eq!(
            seed.payer_rows
                .iter()
                .filter(|row| row.included)
                .map(|row| row.user_id.as_str())
                .collect::<Vec<_>>(),
            vec!["bob"]
        );
        assert_eq!(
            seed.share_rows
                .iter()
                .filter(|row| row.included)
                .map(|row| row.user_id.as_str())
                .collect::<Vec<_>>(),
            vec!["bob"]
        );
        assert_eq!(seed.share_rows.len(), 2);
        let bill = BillEditorExistingBill {
            id: "bill".into(),
            amount_cents: 100,
            description: "Dinner".into(),
            payers: vec![BillShareInput {
                user_id: "alice".into(),
                shares: 2,
            }],
            payees: vec![BillShareInput {
                user_id: "alice".into(),
                shares: 3,
            }],
        };
        let amended = amend_bill_seed(&bill, "USD".into(), &users);
        assert!(
            amended
                .payer_rows
                .iter()
                .any(|row| row.archived && row.included && row.shares == "2")
        );
        assert!(
            amended
                .share_rows
                .iter()
                .any(|row| row.archived && row.included && row.shares == "3")
        );
    }

    #[test]
    fn amount_conversion_uses_garde_bounds_and_checks_overflow() {
        assert_eq!(parse_amount_text("0.00"), Ok(0));
        assert_eq!(parse_amount_text("20000000.00"), Ok(2_000_000_000));
        for input in ["20000000.01", "92233720368547758.07"] {
            assert_eq!(
                parse_amount_text(input),
                Err(validation::BILL_AMOUNT_ERROR.to_owned())
            );
        }
        for input in [
            "92233720368547758.08",
            "92233720368547759",
            "9223372036854775807",
        ] {
            assert_eq!(
                parse_amount_text(input),
                Err("Amount is too large.".to_owned())
            );
        }
    }

    #[test]
    fn all_archived_users_need_explicit_selection_and_restoring_changes_defaults() {
        let mut users = vec![user("alice", "Alice")];
        users.iter_mut().for_each(|user| user.archived = true);
        let seed = new_bill_seed("USD".into(), &users);
        assert!(seed.payer_rows.iter().all(|row| !row.included));
        assert!(seed.share_rows.iter().all(|row| !row.included));
        assert!(
            build_bill_save_request(
                None,
                "Dinner".into(),
                seed.payer_mode,
                &seed.payer_rows,
                "1.00",
                seed.share_mode,
                &seed.share_rows
            )
            .is_err()
        );
        users.iter_mut().for_each(|user| user.archived = false);
        let restored = new_bill_seed("USD".into(), &users);
        assert!(restored.payer_rows.iter().all(|row| row.included));
        assert!(restored.share_rows.iter().all(|row| row.included));
    }

    #[test]
    fn new_bill_seed_selects_first_payer_and_all_payees() {
        let seed = new_bill_seed(
            "USD".to_owned(),
            &[user("alice", "Alice"), user("bob", "Bob")],
        );

        assert_eq!(seed.prev_bill_id, None);
        assert_eq!(seed.payer_mode, ShareMode::Equal);
        assert_eq!(seed.share_mode, ShareMode::Equal);
        assert_eq!(
            seed.payer_rows
                .iter()
                .map(|row| (row.user_id.as_str(), row.included, row.shares.as_str()))
                .collect::<Vec<_>>(),
            vec![("alice", true, "1"), ("bob", false, "1")]
        );
        assert!(seed.share_rows.iter().all(|row| row.included));
    }

    #[test]
    fn amend_bill_seed_preserves_custom_participants_and_share_modes() {
        let bill = BillEditorExistingBill {
            id: "bill-1".to_owned(),
            amount_cents: 1234,
            description: "Dinner".to_owned(),
            payers: vec![BillShareInput {
                user_id: "alice".to_owned(),
                shares: 2,
            }],
            payees: vec![
                BillShareInput {
                    user_id: "alice".to_owned(),
                    shares: 1,
                },
                BillShareInput {
                    user_id: "bob".to_owned(),
                    shares: 3,
                },
            ],
        };

        let seed = amend_bill_seed(
            &bill,
            "USD".to_owned(),
            &[user("alice", "Alice"), user("bob", "Bob")],
        );

        assert_eq!(seed.prev_bill_id.as_deref(), Some("bill-1"));
        assert_eq!(seed.amount_text, "12.34");
        assert_eq!(seed.payer_mode, ShareMode::Custom);
        assert_eq!(seed.share_mode, ShareMode::Custom);
        assert_eq!(seed.payer_rows[0].shares, "2");
        assert_eq!(seed.share_rows[1].shares, "3");
    }

    #[test]
    fn amending_a_small_refund_preserves_its_sign() {
        let bill = BillEditorExistingBill {
            id: "refund".into(),
            amount_cents: -1,
            description: "Refund".into(),
            payers: vec![],
            payees: vec![],
        };
        let seed = amend_bill_seed(&bill, "USD".into(), &[]);
        assert_eq!(seed.amount_text, "-0.01");
        assert_eq!(parse_amount_text(&seed.amount_text), Ok(-1));
    }

    #[test]
    fn incomplete_share_text_survives_equal_mode_and_fails_only_in_custom_mode() {
        let rows = vec![bill_share_draft("alice", true, "1+")];
        assert!(selected_shares(&rows, ShareMode::Equal, "payer").is_ok());
        assert_eq!(
            selected_shares(&rows, ShareMode::Custom, "payer"),
            Err(validation::SHARE_WEIGHT_ERROR.to_owned())
        );
        assert_eq!(rows[0].shares, "1+");
    }

    #[test]
    fn bill_save_request_rejects_invalid_custom_payer_shares_when_submitted() {
        let payer_rows = vec![bill_share_draft("alice", true, "")];
        let share_rows = vec![bill_share_draft("alice", true, "1")];

        let result = build_bill_save_request(
            None,
            "Coffee".to_owned(),
            ShareMode::Custom,
            &payer_rows,
            "12.00",
            ShareMode::Equal,
            &share_rows,
        );

        let error = match result {
            Ok(_) => panic!("invalid custom payer shares should fail on submission"),
            Err(error) => error,
        };
        assert_eq!(error, validation::SHARE_WEIGHT_ERROR);
    }

    #[test]
    fn bill_save_request_evaluates_amount_and_share_arithmetic_together() {
        let payer_rows = vec![bill_share_draft("alice", true, "1+1")];
        let share_rows = vec![
            bill_share_draft("alice", true, "4 - 1"),
            bill_share_draft("bob", true, "2+2"),
        ];

        let request = build_bill_save_request(
            None,
            "Lunch".to_owned(),
            ShareMode::Custom,
            &payer_rows,
            "12.50 + 0,5 - 18",
            ShareMode::Custom,
            &share_rows,
        )
        .expect("valid arithmetic should submit");
        assert_eq!(request.amount_cents, -500);

        assert_eq!(
            request.payers,
            vec![BillShareInput {
                user_id: "alice".to_owned(),
                shares: 2,
            }]
        );
        assert_eq!(
            request.shares,
            vec![
                BillShareInput {
                    user_id: "alice".to_owned(),
                    shares: 3,
                },
                BillShareInput {
                    user_id: "bob".to_owned(),
                    shares: 4,
                },
            ]
        );
    }

    #[test]
    fn bill_save_request_rejects_share_arithmetic_without_positive_result() {
        let payer_rows = vec![bill_share_draft("alice", true, "1")];
        let share_rows = vec![bill_share_draft("alice", true, "2-2")];

        let result = build_bill_save_request(
            None,
            "Lunch".to_owned(),
            ShareMode::Equal,
            &payer_rows,
            "21.00",
            ShareMode::Custom,
            &share_rows,
        );

        let error = match result {
            Ok(_) => panic!("non-positive share arithmetic should fail on submission"),
            Err(error) => error,
        };
        assert_eq!(error, validation::SHARE_WEIGHT_ERROR);
    }

    #[test]
    fn bill_save_request_builds_with_valid_custom_shares_on_submission() {
        let payer_rows = vec![
            bill_share_draft("alice", true, "2"),
            bill_share_draft("bob", false, "not validated while excluded"),
        ];
        let share_rows = vec![
            bill_share_draft("alice", true, "1"),
            bill_share_draft("bob", true, "3"),
        ];

        let request = build_bill_save_request(
            Some("previous-bill".to_owned()),
            "Dinner".to_owned(),
            ShareMode::Custom,
            &payer_rows,
            "12.30",
            ShareMode::Custom,
            &share_rows,
        )
        .expect("valid custom shares should submit");

        assert_eq!(request.prev_bill_id.as_deref(), Some("previous-bill"));
        assert_eq!(request.description, "Dinner");
        assert_eq!(request.amount_cents, 1230);
        assert_eq!(
            request.payers,
            vec![BillShareInput {
                user_id: "alice".to_owned(),
                shares: 2,
            }]
        );
        assert_eq!(
            request.shares,
            vec![
                BillShareInput {
                    user_id: "alice".to_owned(),
                    shares: 1,
                },
                BillShareInput {
                    user_id: "bob".to_owned(),
                    shares: 3,
                },
            ]
        );
    }
}
