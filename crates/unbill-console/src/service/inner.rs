// UnbillConsole: top-level facade consumed by CLI and TUI.

use std::collections::HashMap;
use std::sync::Arc;

use automerge::sync;
use tokio::sync::{Mutex, broadcast, watch};
use unbill_asymmetric_channel::{AsymChannel, AsymChannelEvent};

use crate::conflict::{self, ConflictGroup};
use crate::error::{Result, UnbillError};
use garde::validate::Validate as _;

use crate::model::{
    BillId, Currency, Device, EffectiveBills, LedgerId, LedgerMeta, NewBill, NewDevice, NewLedger,
    NewUser, NewUserName, NodeId, Timestamp, User, UserId,
};

use crate::settlement;
use unbill_event::ServiceEvent;
use unbill_model::LedgerDoc;

// sirno:witness:console-service:begin
pub struct UnbillConsole {
    channel: Arc<dyn AsymChannel>,
    events: broadcast::Sender<ServiceEvent>,
    cache: Arc<Mutex<HashMap<LedgerId, LedgerDoc>>>,
}
// sirno:witness:console-service:end

/// Values needed to render a ledger row without repeated channel reads.
pub struct LedgerOverview {
    pub meta: LedgerMeta,
    pub users: Vec<crate::model::User>,
    pub bills: EffectiveBills,
    pub devices: Vec<Device>,
}

impl LedgerOverview {
    fn from_doc(meta: LedgerMeta, doc: &LedgerDoc) -> Result<Self> {
        let ledger = doc.get_ledger()?;
        let bills = EffectiveBills::from_bills(&ledger.bills);
        Ok(Self::from_ledger(meta, &ledger, bills))
    }

    fn from_ledger(meta: LedgerMeta, ledger: &crate::model::Ledger, bills: EffectiveBills) -> Self {
        Self {
            meta,
            users: ledger.users.clone(),
            bills,
            devices: ledger.devices.clone(),
        }
    }
}

/// Values needed to render a ledger detail from one authorized document read.
pub struct LedgerDetailSnapshot {
    pub overview: LedgerOverview,
    pub conflicts: Vec<ConflictGroup>,
    pub settlement: settlement::Settlement,
    pub emoji_fingerprint: String,
}

impl UnbillConsole {
    pub async fn ledger_overviews(&self) -> Result<Vec<LedgerOverview>> {
        let metas = self.channel.list_ledgers().await?;
        let mut overviews = Vec::with_capacity(metas.len());
        for meta in metas {
            let id = meta.ledger_id;
            let doc = self.take_doc_authorized(id).await?;
            let result = LedgerOverview::from_doc(meta, &doc);
            self.put_doc(id, doc).await;
            overviews.push(result?);
        }
        Ok(overviews)
    }

    pub async fn ledger_detail_snapshot(
        &self,
        ledger_id: LedgerId,
    ) -> Result<LedgerDetailSnapshot> {
        let meta = self
            .channel
            .list_ledgers()
            .await?
            .into_iter()
            .find(|meta| meta.ledger_id == ledger_id)
            .ok_or_else(|| UnbillError::LedgerNotFound(ledger_id.to_string()))?;
        let mut doc = self.take_doc_authorized(ledger_id).await?;
        let result = (|| {
            let ledger = doc.get_ledger()?;
            let bills = EffectiveBills::from_bills(&ledger.bills);
            Ok(LedgerDetailSnapshot {
                overview: LedgerOverview::from_ledger(meta, &ledger, bills),
                conflicts: conflict::detect(&ledger.bills),
                settlement: settlement::compute_settlement(&ledger),
                emoji_fingerprint: crate::fingerprint::sha256_to_emojis(&doc.state_hash()),
            })
        })();
        self.put_doc(ledger_id, doc).await;
        result
    }

    async fn refresh_authorized_ledgers(&self) -> Result<()> {
        let metas = self.channel.list_ledgers().await?;
        let mut fresh = HashMap::new();
        for meta in metas {
            let mut doc = LedgerDoc::empty();
            if sync_doc(&*self.channel, meta.ledger_id, &mut doc)
                .await
                .is_ok()
                && !doc.is_empty()
            {
                fresh.insert(meta.ledger_id, doc);
            }
        }
        *self.cache.lock().await = fresh;
        Ok(())
    }

    pub async fn register_account(&self, name: &str, password: &str) -> Result<()> {
        self.channel.register(name, password).await
    }
    pub async fn login(&self, name: &str, password: &str) -> Result<String> {
        let token = self.channel.login(name, password).await?;
        self.refresh_authorized_ledgers().await?;
        Ok(token)
    }
    pub async fn resume_session(&self, token: &str) -> Result<String> {
        let name = self.channel.resume_session(token).await?;
        self.refresh_authorized_ledgers().await?;
        Ok(name)
    }
    pub async fn logout(&self) -> Result<()> {
        self.channel.logout().await?;
        self.cache.lock().await.clear();
        Ok(())
    }
    pub async fn change_password(&self, old: &str, new: &str) -> Result<()> {
        self.channel.change_password(old, new).await?;
        self.cache.lock().await.clear();
        Ok(())
    }
    pub async fn list_accounts(&self) -> Result<Vec<String>> {
        self.channel.list_accounts().await
    }
    pub async fn current_account(&self) -> Result<String> {
        self.channel.current_account().await
    }
    pub async fn share_ledger(&self, id: LedgerId, name: &str) -> Result<()> {
        self.channel.share_ledger(id, name).await
    }
    // sirno:witness:console-service:begin
    /// Wire the console to a channel, prime the ledger cache, and start the
    /// event bridge.
    pub async fn open(channel: Arc<dyn AsymChannel>) -> Arc<Self> {
        let (events, _) = broadcast::channel(256);
        let cache: Arc<Mutex<HashMap<LedgerId, LedgerDoc>>> = Arc::new(Mutex::new(HashMap::new()));

        // Prime the cache with every ledger the device already knows about.
        if let Ok(metas) = channel.list_ledgers().await {
            let mut map = cache.lock().await;
            for meta in metas {
                let mut doc = LedgerDoc::empty();
                if sync_doc(&*channel, meta.ledger_id, &mut doc).await.is_ok() && !doc.is_empty() {
                    map.insert(meta.ledger_id, doc);
                }
            }
        }

        let console = Arc::new(Self {
            channel,
            events,
            cache,
        });

        // Bridge AsymChannelEvents → ServiceEvents and refresh the cache.
        // The async body is identical on both targets; only the spawn call differs.
        {
            let mut ch_rx = console.channel.subscribe_to_server();
            let events_tx = console.events.clone();
            let cache = Arc::clone(&console.cache);
            let channel = Arc::clone(&console.channel);
            let fut = async move {
                loop {
                    let evt = match ch_rx.recv().await {
                        Ok(evt) => evt,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    match evt {
                        AsymChannelEvent::BleSnapshotChanged => {}
                        AsymChannelEvent::LedgerUpdated { ledger_id } => {
                            let mut doc = cache
                                .lock()
                                .await
                                .remove(&ledger_id)
                                .unwrap_or_else(LedgerDoc::empty);
                            if sync_doc(&*channel, ledger_id, &mut doc).await.is_ok()
                                && !doc.is_empty()
                            {
                                cache.lock().await.insert(ledger_id, doc);
                            }
                            if events_tx
                                .send(ServiceEvent::LedgerUpdated {
                                    ledger_id: ledger_id.to_string(),
                                })
                                .is_err()
                            {
                                tracing::warn!("LedgerUpdated event dropped: no subscribers");
                            }
                        }
                    }
                }
            };
            #[cfg(not(target_arch = "wasm32"))]
            tokio::spawn(fut);
            #[cfg(target_arch = "wasm32")]
            wasm_bindgen_futures::spawn_local(fut);
        }

        console
    }
    // sirno:witness:console-service:end

    // -----------------------------------------------------------------------
    // Ledger lifecycle
    // -----------------------------------------------------------------------

    // sirno:witness:console-service:begin
    pub async fn create_ledger(&self, input: NewLedger) -> Result<LedgerId> {
        input
            .validate()
            .map_err(|e| UnbillError::Validation(e.to_string()))?;
        let now = Timestamp::now()?;
        let ledger_id = LedgerId::new();
        let mut doc = LedgerDoc::new(ledger_id, input.name.clone(), input.currency, now)?;
        doc.add_device(
            NewDevice {
                node_id: self.channel.device_id(),
                label: unbill_model::DeviceLabel::new("Unnamed device".into())?,
            },
            now,
        )?;
        let meta = LedgerMeta {
            archived: false,
            ledger_id,
            name: input.name,
            currency: input.currency,
            created_at: now,
            updated_at: now,
        };
        self.persist_new_ledger(doc, &meta).await?;
        Ok(ledger_id)
    }

    /// Archive or restore only this device's ledger list preference.
    pub async fn set_ledger_archived(&self, ledger_id: LedgerId, archived: bool) -> Result<()> {
        self.channel.set_ledger_archived(ledger_id, archived).await
    }

    pub async fn list_ledgers(&self) -> Result<Vec<LedgerMeta>> {
        self.channel.list_ledgers().await
    }
    // sirno:witness:console-service:end

    // sirno:witness:ledger-clone:begin
    /// Create an independent, active copy of a local ledger, even if it is archived.
    pub async fn clone_ledger(&self, source_id: LedgerId) -> Result<LedgerId> {
        let now = Timestamp::now()?;
        let ledger_id = LedgerId::new();
        let device = NewDevice {
            node_id: self.channel.device_id(),
            label: unbill_model::DeviceLabel::new("Unnamed device".into())?,
        };
        let source = self.take_doc(source_id).await?;
        let copy = source.clone_as(ledger_id, device, now);
        self.put_doc(source_id, source).await;
        let (doc, meta) = copy?;
        self.persist_new_ledger(doc, &meta).await?;
        Ok(ledger_id)
    }

    async fn persist_new_ledger(&self, mut doc: LedgerDoc, meta: &LedgerMeta) -> Result<()> {
        self.channel.save_ledger_meta(meta).await?;
        sync_doc(&*self.channel, meta.ledger_id, &mut doc).await?;
        self.put_doc(meta.ledger_id, doc).await;
        Ok(())
    }
    // sirno:witness:ledger-clone:end

    // sirno:witness:ledger-rename:begin
    pub async fn rename_ledger(&self, ledger_id: LedgerId, name: &str) -> Result<()> {
        let mut doc = self.take_doc(ledger_id).await?;
        if let Err(error) = doc.rename(name) {
            self.put_doc(ledger_id, doc).await;
            return Err(error);
        }
        sync_doc(&*self.channel, ledger_id, &mut doc).await?;
        self.put_doc(ledger_id, doc).await;
        Ok(())
    }
    // sirno:witness:ledger-rename:end

    // sirno:witness:emoji-fingerprint:begin
    /// Return the current projected ledger state's six-emoji fingerprint.
    ///
    /// Calculates the ledger's state hash internally. Like other console
    /// reads, this uses the cached projection or syncs from the device when
    /// the cache is cold. Unknown ledger IDs return a ledger-not-found error.
    pub async fn ledger_emojis(&self, ledger_id: LedgerId) -> Result<String> {
        let mut doc = self.take_doc(ledger_id).await?;
        let emojis = crate::fingerprint::sha256_to_emojis(&doc.state_hash());
        self.put_doc(ledger_id, doc).await;
        Ok(emojis)
    }
    // sirno:witness:emoji-fingerprint:end

    // -----------------------------------------------------------------------
    // Bills
    // -----------------------------------------------------------------------

    // sirno:witness:bill-amendment:begin
    pub async fn add_bill(&self, ledger_id: LedgerId, input: NewBill) -> Result<BillId> {
        self.add_bill_with_id(ledger_id, input, BillId::new()).await
    }

    /// Save using the same ID used to preview deterministic rounding.
    pub async fn add_bill_with_id(
        &self,
        ledger_id: LedgerId,
        input: NewBill,
        bill_id: BillId,
    ) -> Result<BillId> {
        input
            .validate()
            .map_err(|e| UnbillError::Validation(e.to_string()))?;
        let now = Timestamp::now()?;
        let mut doc = self.take_doc(ledger_id).await?;
        let bill_id = doc.add_bill_with_id(input, self.channel.device_id(), now, bill_id)?;
        sync_doc(&*self.channel, ledger_id, &mut doc).await?;
        self.put_doc(ledger_id, doc).await;
        self.touch_meta(ledger_id, now).await?;
        if self
            .events
            .send(ServiceEvent::LedgerUpdated {
                ledger_id: ledger_id.to_string(),
            })
            .is_err()
        {
            tracing::warn!("LedgerUpdated event dropped: no subscribers");
        }
        Ok(bill_id)
    }
    // sirno:witness:bill-amendment:end

    pub async fn list_bills(&self, ledger_id: LedgerId) -> Result<EffectiveBills> {
        let doc = self.take_doc(ledger_id).await?;
        let result = doc.list_bills();
        self.put_doc(ledger_id, doc).await;
        result
    }

    // -----------------------------------------------------------------------
    // Users
    // -----------------------------------------------------------------------

    // sirno:witness:users-and-devices:begin
    pub async fn add_user(&self, ledger_id: LedgerId, input: NewUser) -> Result<()> {
        input
            .validate()
            .map_err(|e| UnbillError::Validation(e.to_string()))?;
        let now = Timestamp::now()?;
        let mut doc = self.take_doc(ledger_id).await?;
        doc.add_user(input, now)?;
        sync_doc(&*self.channel, ledger_id, &mut doc).await?;
        self.put_doc(ledger_id, doc).await;
        self.touch_meta(ledger_id, now).await?;
        if self
            .events
            .send(ServiceEvent::LedgerUpdated {
                ledger_id: ledger_id.to_string(),
            })
            .is_err()
        {
            tracing::warn!("LedgerUpdated event dropped: no subscribers");
        }
        Ok(())
    }

    pub async fn set_user_archived(
        &self,
        ledger_id: LedgerId,
        user_id: UserId,
        archived: bool,
    ) -> Result<()> {
        let now = Timestamp::now()?;
        let mut doc = self.take_doc(ledger_id).await?;
        if let Err(error) = doc.set_user_archived(&user_id, archived) {
            self.put_doc(ledger_id, doc).await;
            return Err(error);
        }
        let result = sync_doc(&*self.channel, ledger_id, &mut doc).await;
        self.put_doc(ledger_id, doc).await;
        result?;
        self.touch_meta(ledger_id, now).await?;
        let _ = self.events.send(ServiceEvent::LedgerUpdated {
            ledger_id: ledger_id.to_string(),
        });
        Ok(())
    }

    pub async fn list_users(&self, ledger_id: LedgerId) -> Result<Vec<User>> {
        let doc = self.take_doc(ledger_id).await?;
        let result = doc.list_users();
        self.put_doc(ledger_id, doc).await;
        result
    }

    /// Create a brand-new user, add them to the ledger, and return the created `User`.
    pub async fn create_user(&self, ledger_id: LedgerId, input: NewUserName) -> Result<User> {
        input
            .validate()
            .map_err(|e| UnbillError::Validation(e.to_string()))?;
        let now = Timestamp::now()?;
        let user_id = UserId::new();
        let mut doc = self.take_doc(ledger_id).await?;
        doc.add_user(
            NewUser {
                user_id,
                display_name: input.display_name.clone(),
            },
            now,
        )?;
        sync_doc(&*self.channel, ledger_id, &mut doc).await?;
        self.put_doc(ledger_id, doc).await;
        self.touch_meta(ledger_id, now).await?;
        if self
            .events
            .send(ServiceEvent::LedgerUpdated {
                ledger_id: ledger_id.to_string(),
            })
            .is_err()
        {
            tracing::warn!("LedgerUpdated event dropped: no subscribers");
        }
        Ok(User {
            user_id,
            display_name: input.display_name,
            archived: false,
            added_at: now,
        })
    }

    /// Return all unique users across every ledger on this device, deduplicated by `user_id`.
    pub async fn list_all_users(&self) -> Result<Vec<User>> {
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();
        for meta in self.channel.list_ledgers().await? {
            let doc = self.take_doc(meta.ledger_id).await?;
            let users = doc.list_users()?;
            self.put_doc(meta.ledger_id, doc).await;
            for user in users {
                if seen.insert(user.user_id) {
                    result.push(user);
                }
            }
        }
        Ok(result)
    }
    pub async fn set_device_label(
        &self,
        ledger_id: LedgerId,
        node_id: NodeId,
        label: unbill_model::DeviceLabel,
    ) -> Result<()> {
        let now = Timestamp::now()?;
        let mut doc = self.take_doc(ledger_id).await?;
        let result = doc.set_device_label(&node_id, label);
        if let Err(error) = result {
            self.put_doc(ledger_id, doc).await;
            return Err(error);
        }
        let result = sync_doc(&*self.channel, ledger_id, &mut doc).await;
        self.put_doc(ledger_id, doc).await;
        result?;
        self.touch_meta(ledger_id, now).await
    }
    // sirno:witness:users-and-devices:end

    // -----------------------------------------------------------------------
    // Devices
    // -----------------------------------------------------------------------

    // sirno:witness:users-and-devices:begin
    pub async fn add_device(&self, ledger_id: LedgerId, input: NewDevice) -> Result<()> {
        let now = Timestamp::now()?;
        let mut doc = self.take_doc(ledger_id).await?;
        doc.add_device(input, now)?;
        sync_doc(&*self.channel, ledger_id, &mut doc).await?;
        self.put_doc(ledger_id, doc).await;
        self.touch_meta(ledger_id, now).await?;
        Ok(())
    }

    pub async fn list_devices(&self, ledger_id: LedgerId) -> Result<Vec<Device>> {
        let doc = self.take_doc(ledger_id).await?;
        let result = doc.list_devices();
        self.put_doc(ledger_id, doc).await;
        result
    }

    // sirno:witness:users-and-devices:end

    // -----------------------------------------------------------------------
    // Settlement
    // -----------------------------------------------------------------------

    // sirno:witness:console-service:begin
    /// Calculate both sides of a bill without accessing or changing a ledger.
    ///
    /// The same calculation serves saved bills and unsaved drafts.
    ///
    /// Accepts totals up to `i32::MAX` cents in either direction and nonempty
    /// lists of positive weights with at most `i32::MAX` entries per side. Returns
    /// a validation error if either side is invalid. Ledger membership,
    /// descriptions, and the other requirements for saving a bill are not checked.
    ///
    /// `bill_id` seeds deterministic rounding. Keep it stable for repeated draft
    /// previews and pass it to [`Self::add_bill_with_id`] when saving.
    pub fn calculate_bill_split(
        &self,
        payers: &[crate::model::Share],
        payees: &[crate::model::Share],
        amount_cents: i64,
        bill_id: BillId,
    ) -> Result<settlement::BillSplit> {
        const LIMIT: i64 = i32::MAX as i64;
        if !(-LIMIT..=LIMIT).contains(&amount_cents) {
            return Err(UnbillError::Validation(format!(
                "split amount must be between -{LIMIT} and {LIMIT} cents"
            )));
        }

        for (side, shares) in [("payer", payers), ("payee", payees)] {
            if shares.is_empty() {
                return Err(UnbillError::Validation(format!(
                    "at least one {side} is required"
                )));
            }
            if i32::try_from(shares.len()).is_err() {
                return Err(UnbillError::Validation(format!("too many {side} shares")));
            }
            if let Some(index) = shares.iter().position(|share| share.shares == 0) {
                return Err(UnbillError::Validation(format!(
                    "{side} at index {index} must have a positive share weight"
                )));
            }
        }

        // These checks establish split_shares_requires for each side:
        // nonempty positive weights, and at most i32::MAX u32 weights sum within i64.
        // The bounded total also keeps each total * weight product within i64.
        Ok(settlement::calculate_bill_split(
            payers,
            payees,
            amount_cents,
            bill_id,
        ))
    }
    // sirno:witness:console-service:end

    // sirno:witness:settlement:begin
    /// Compute net settlement for a user across all ledgers they participate in,
    /// grouped by currency.  Each ledger is settled independently via the
    /// verified pipeline; results are then merged by currency and filtered
    /// to transactions involving the user.
    pub async fn compute_settlement_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<settlement::Settlement>> {
        let mut by_currency: std::collections::HashMap<Currency, Vec<settlement::Transaction>> =
            std::collections::HashMap::new();

        for meta in self.channel.list_ledgers().await? {
            let doc = self.take_doc(meta.ledger_id).await?;
            let ledger = doc.get_ledger()?;
            self.put_doc(meta.ledger_id, doc).await;
            if !ledger.users.iter().any(|u| u.user_id == user_id) {
                continue;
            }
            let s = settlement::compute_settlement(&ledger);
            let txns = by_currency.entry(s.currency).or_default();
            txns.extend(
                s.transactions
                    .into_iter()
                    .filter(|t| t.from_user_id == user_id || t.to_user_id == user_id),
            );
        }

        let results: Vec<_> = by_currency
            .into_iter()
            .filter(|(_, txns)| !txns.is_empty())
            .map(|(currency, transactions)| settlement::Settlement {
                currency,
                transactions,
            })
            .collect();
        Ok(results)
    }

    /// Compute settlement for a single ledger.
    pub async fn settle_ledger(
        &self,
        ledger_id: LedgerId,
    ) -> crate::error::Result<settlement::Settlement> {
        let doc = self.take_doc(ledger_id).await?;
        let ledger = doc.get_ledger()?;
        let result = settlement::compute_settlement(&ledger);
        self.put_doc(ledger_id, doc).await;
        Ok(result)
    }
    // sirno:witness:settlement:end

    // -----------------------------------------------------------------------
    // Conflict detection
    // -----------------------------------------------------------------------

    // sirno:witness:conflict-detection:begin
    pub async fn detect_conflicts(&self, ledger_id: LedgerId) -> Result<Vec<ConflictGroup>> {
        let doc = self.take_doc(ledger_id).await?;
        let all_bills = doc.list_all_bills()?;
        self.put_doc(ledger_id, doc).await;
        Ok(conflict::detect(&all_bills))
    }
    // sirno:witness:conflict-detection:end

    // -----------------------------------------------------------------------
    // Metadata pass-throughs (used by server router)
    // -----------------------------------------------------------------------

    // sirno:witness:asymmetric-channel:begin
    pub async fn save_ledger_meta(&self, meta: &LedgerMeta) -> Result<()> {
        self.channel.save_ledger_meta(meta).await
    }

    /// One round of Automerge sync — device side. Used by the HTTP server.
    pub async fn asym_sync(&self, ledger_id: LedgerId, bytes: Vec<u8>) -> Result<Option<Vec<u8>>> {
        self.channel.asym_sync(ledger_id, bytes).await
    }
    // sirno:witness:asymmetric-channel:end

    // -----------------------------------------------------------------------
    // Invitations and sync
    // -----------------------------------------------------------------------

    // sirno:witness:sync-behavior:begin
    pub async fn create_invitation(&self, ledger_id: LedgerId) -> Result<String> {
        self.channel.create_invitation(ledger_id).await
    }

    pub async fn join_ledger(&self, url: &str, label: unbill_model::DeviceLabel) -> Result<()> {
        self.channel.join_ledger(url.to_owned(), label).await
    }

    pub async fn sync_once(&self, peer: NodeId) -> Result<()> {
        self.channel.trigger_peer_sync(peer).await
    }
    // sirno:witness:sync-behavior:end

    // -----------------------------------------------------------------------
    // Events and identity
    // -----------------------------------------------------------------------

    pub async fn service_build_info(&self) -> Result<unbill_build_info::BuildInfo> {
        self.channel.build_info().await
    }

    /// Snapshot of the connected device's BLE observations, not a presence guarantee.
    pub async fn ble_snapshot(&self) -> Result<unbill_model::BleSnapshot> {
        self.channel.ble_snapshot().await
    }

    // sirno:witness:ble-transport:begin
    /// Initial BLE snapshot followed by changes. Drop the receiver to unsubscribe.
    /// Intermediate states may be coalesced; this is current state, not an audit log.
    pub async fn subscribe_ble(&self) -> Result<watch::Receiver<unbill_model::BleSnapshot>> {
        let mut events = self.channel.subscribe_to_server();
        let initial = self.channel.ble_snapshot().await?;
        let (tx, rx) = watch::channel(initial);
        let channel = Arc::clone(&self.channel);
        let task = async move {
            loop {
                tokio::select! {
                    _ = tx.closed() => break,
                    event = events.recv() => {
                        match event {
                            Ok(AsymChannelEvent::LedgerUpdated { .. }) => continue,
                            Err(broadcast::error::RecvError::Closed) => break,
                            Ok(AsymChannelEvent::BleSnapshotChanged)
                            | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        }
                        let snapshot = tokio::select! {
                            _ = tx.closed() => break,
                            result = channel.ble_snapshot() => match result {
                                Ok(snapshot) => snapshot,
                                Err(error) => {
                                    tracing::warn!(%error, "BLE subscription refresh failed");
                                    break;
                                }
                            },
                        };
                        tx.send_if_modified(|current| {
                            if *current == snapshot { return false; }
                            *current = snapshot;
                            true
                        });
                    }
                }
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        tokio::spawn(task);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(task);
        Ok(rx)
    }
    // sirno:witness:ble-transport:end

    pub fn device_id(&self) -> NodeId {
        self.channel.device_id()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServiceEvent> {
        self.events.subscribe()
    }

    // -----------------------------------------------------------------------
    // Internals
    // -----------------------------------------------------------------------

    /// Remove the doc for `ledger_id` from the cache and return it.
    /// Falls back to a full sync from the device if the cache is cold.
    // sirno:witness:console-service:begin
    async fn take_doc(&self, ledger_id: LedgerId) -> Result<LedgerDoc> {
        if !self
            .channel
            .list_ledgers()
            .await?
            .iter()
            .any(|meta| meta.ledger_id == ledger_id)
        {
            self.cache.lock().await.remove(&ledger_id);
            return Err(UnbillError::LedgerNotFound(ledger_id.to_string()));
        }
        self.take_doc_authorized(ledger_id).await
    }

    /// The caller has already checked the ledger in the channel's current grant list.
    async fn take_doc_authorized(&self, ledger_id: LedgerId) -> Result<LedgerDoc> {
        if let Some(doc) = self.cache.lock().await.remove(&ledger_id) {
            return Ok(doc);
        }
        let mut doc = LedgerDoc::empty();
        sync_doc(&*self.channel, ledger_id, &mut doc).await?;
        if doc.is_empty() {
            return Err(UnbillError::LedgerNotFound(ledger_id.to_string()));
        }
        Ok(doc)
    }

    /// Insert `doc` back into the cache under `ledger_id`.
    async fn put_doc(&self, ledger_id: LedgerId, doc: LedgerDoc) {
        self.cache.lock().await.insert(ledger_id, doc);
    }

    /// Update `updated_at` in the stored metadata for a ledger.
    async fn touch_meta(&self, ledger_id: LedgerId, updated_at: Timestamp) -> Result<()> {
        let mut metas = self.channel.list_ledgers().await?;
        if let Some(meta) = metas.iter_mut().find(|m| m.ledger_id == ledger_id) {
            meta.updated_at = updated_at;
            self.channel.save_ledger_meta(meta).await?;
        }
        Ok(())
    }
    // sirno:witness:console-service:end
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Run a full Automerge sync loop between the console's local `doc` and the
/// device via `channel`. Works for both initial fetch (empty doc) and push
/// (doc already contains local mutations).
// sirno:witness:asymmetric-channel:begin
async fn sync_doc(
    channel: &dyn AsymChannel,
    ledger_id: LedgerId,
    doc: &mut LedgerDoc,
) -> Result<()> {
    let mut sync_state = sync::State::new();
    while let Some(msg) = doc.generate_sync_message(&mut sync_state) {
        match channel.asym_sync(ledger_id, msg.encode()).await? {
            Some(resp_bytes) => {
                let resp = sync::Message::decode(&resp_bytes)
                    .map_err(|e| UnbillError::Automerge(e.to_string()))?;
                doc.receive_sync_message(&mut sync_state, resp)
                    .map_err(|e| UnbillError::Automerge(e.to_string()))?;
            }
            None => break,
        }
    }
    Ok(())
}
// sirno:witness:asymmetric-channel:end

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BillId, NewLedger, Share};
    use unbill_asymmetric_channel::AsymChannelEvent;
    use unbill_storage::LedgerStore;
    use unbill_store_memory::InMemoryStore;

    // -----------------------------------------------------------------------
    // MockAsymChannel — in-process device backed by InMemoryStore
    // -----------------------------------------------------------------------

    struct MockAsymChannel {
        store: Arc<dyn LedgerStore>,
        device_id: NodeId,
        events: broadcast::Sender<AsymChannelEvent>,
        ble: Mutex<unbill_model::BleSnapshot>,
        ble_reads: std::sync::atomic::AtomicUsize,
        ledger_reads: std::sync::atomic::AtomicUsize,
    }

    impl MockAsymChannel {
        async fn new(store: Arc<dyn LedgerStore>) -> Arc<Self> {
            store.create_secret_key().await.unwrap();
            let device_id = store.get_device_id().await.unwrap();
            let (events, _) = broadcast::channel(1);
            Arc::new(Self {
                store,
                device_id,
                events,
                ble: Mutex::new(unbill_model::BleSnapshot {
                    state: unbill_model::BleState::Disabled,
                    discovered_node_ids: Vec::new(),
                    peers: Vec::new(),
                }),
                ble_reads: std::sync::atomic::AtomicUsize::new(0),
                ledger_reads: std::sync::atomic::AtomicUsize::new(0),
            })
        }
    }

    #[async_trait::async_trait]
    impl AsymChannel for MockAsymChannel {
        async fn ble_snapshot(&self) -> Result<unbill_model::BleSnapshot> {
            self.ble_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(self.ble.lock().await.clone())
        }

        async fn build_info(&self) -> Result<unbill_build_info::BuildInfo> {
            Ok(unbill_build_info::BuildInfo {
                version: "test-service".to_owned(),
                built_at_utc: "2026-10-09T21:45:00Z".to_owned(),
            })
        }
        fn device_id(&self) -> NodeId {
            self.device_id.clone()
        }

        async fn create_invitation(&self, _: LedgerId) -> Result<String> {
            unimplemented!()
        }
        async fn join_ledger(&self, _: String, _: unbill_model::DeviceLabel) -> Result<()> {
            unimplemented!()
        }
        async fn trigger_peer_sync(&self, _: NodeId) -> Result<()> {
            unimplemented!()
        }

        async fn asym_sync(&self, ledger_id: LedgerId, bytes: Vec<u8>) -> Result<Option<Vec<u8>>> {
            use automerge::sync::Message;
            let id_str = ledger_id.to_string();
            let client_msg =
                Message::decode(&bytes).map_err(|e| UnbillError::Automerge(e.to_string()))?;
            let mut doc = self
                .store
                .load_ledger(&id_str)
                .await?
                .unwrap_or_else(LedgerDoc::empty);
            let mut sync_state = automerge::sync::State::new();
            doc.receive_sync_message(&mut sync_state, client_msg)
                .map_err(|e| UnbillError::Automerge(e.to_string()))?;
            if !doc.is_empty() {
                self.store.save_ledger(&id_str, &mut doc).await?;
            }
            Ok(doc
                .generate_sync_message(&mut sync_state)
                .map(|m| m.encode()))
        }

        async fn list_ledgers(&self) -> Result<Vec<LedgerMeta>> {
            self.ledger_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(self.store.list_ledgers().await?)
        }
        async fn set_ledger_archived(&self, ledger_id: LedgerId, archived: bool) -> Result<()> {
            Ok(self.store.set_ledger_archived(ledger_id, archived).await?)
        }

        async fn save_ledger_meta(&self, meta: &LedgerMeta) -> Result<()> {
            Ok(self.store.save_ledger_meta(meta).await?)
        }

        fn subscribe_to_server(&self) -> broadcast::Receiver<AsymChannelEvent> {
            self.events.subscribe()
        }
    }

    // -----------------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------------

    fn mem_store() -> Arc<dyn LedgerStore> {
        Arc::new(InMemoryStore::default())
    }

    async fn open() -> Arc<UnbillConsole> {
        let store = mem_store();
        let channel = MockAsymChannel::new(store).await;
        UnbillConsole::open(channel).await
    }

    fn usd() -> Currency {
        Currency::from_code("USD").unwrap()
    }

    fn two_way_bill(amount_cents: i64) -> NewBill {
        NewBill {
            amount_cents,
            description: "Dinner".to_owned(),
            payers: vec![Share {
                user_id: UserId::from_u128(1),
                shares: 1,
            }],
            payees: vec![
                Share {
                    user_id: UserId::from_u128(1),
                    shares: 1,
                },
                Share {
                    user_id: UserId::from_u128(2),
                    shares: 1,
                },
            ],
            prev: vec![],
        }
    }

    async fn seed_users(svc: &UnbillConsole, ledger_id: LedgerId) {
        for (n, name) in [(1u128, "Alice"), (2, "Bob")] {
            svc.add_user(
                ledger_id,
                NewUser {
                    user_id: UserId::from_u128(n),
                    display_name: name.into(),
                },
            )
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn ledger_projections_check_grants_once_per_request() {
        use std::sync::atomic::Ordering;

        let channel = MockAsymChannel::new(mem_store()).await;
        let svc = UnbillConsole::open(channel.clone()).await;
        let id = svc
            .create_ledger(NewLedger {
                name: "Projection".into(),
                currency: usd(),
            })
            .await
            .unwrap();

        channel.ledger_reads.store(0, Ordering::SeqCst);
        let overviews = svc.ledger_overviews().await.unwrap();
        assert_eq!(overviews.len(), 1);
        assert_eq!(overviews[0].meta.ledger_id, id);
        assert_eq!(channel.ledger_reads.load(Ordering::SeqCst), 1);

        channel.ledger_reads.store(0, Ordering::SeqCst);
        let detail = svc.ledger_detail_snapshot(id).await.unwrap();
        assert_eq!(detail.overview.meta.ledger_id, id);
        assert_eq!(channel.ledger_reads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn ble_subscription_delivers_initial_changes_and_unsubscribes() {
        use std::sync::atomic::Ordering;
        let channel = MockAsymChannel::new(mem_store()).await;
        let svc = UnbillConsole::open(channel.clone()).await;
        let mut rx = svc.subscribe_ble().await.unwrap();
        assert_eq!(
            rx.borrow_and_update().state,
            unbill_model::BleState::Disabled
        );
        assert_eq!(channel.events.receiver_count(), 2);

        channel.ble.lock().await.state = unbill_model::BleState::Active;
        channel
            .events
            .send(AsymChannelEvent::BleSnapshotChanged)
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), rx.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rx.borrow_and_update().state, unbill_model::BleState::Active);

        // Discovery alone must notify subscribers even though radio state is unchanged.
        let discovered = NodeId::from_seed(9);
        channel.ble.lock().await.discovered_node_ids = vec![discovered.clone()];
        channel
            .events
            .send(AsymChannelEvent::BleSnapshotChanged)
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), rx.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rx.borrow_and_update().discovered_node_ids, vec![discovered]);
        assert!(rx.borrow().observed_node_ids().is_empty());

        // Wait until an unchanged notification has actually been processed.
        let reads = channel.ble_reads.load(Ordering::SeqCst);
        channel
            .events
            .send(AsymChannelEvent::BleSnapshotChanged)
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while channel.ble_reads.load(Ordering::SeqCst) == reads {
                tokio::task::yield_now().await;
            }
            tokio::task::yield_now().await;
        })
        .await
        .unwrap();
        assert!(!rx.has_changed().unwrap());

        drop(rx);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while channel.events.receiver_count() != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn ble_subscription_recovers_latest_state_after_event_lag() {
        let channel = MockAsymChannel::new(mem_store()).await;
        let svc = UnbillConsole::open(channel.clone()).await;
        let mut rx = svc.subscribe_ble().await.unwrap();
        rx.borrow_and_update();
        channel.ble.lock().await.state = unbill_model::BleState::Closed;
        // The mock event buffer holds one item. Overflow it before yielding.
        for _ in 0..8 {
            channel
                .events
                .send(AsymChannelEvent::BleSnapshotChanged)
                .unwrap();
        }
        tokio::time::timeout(std::time::Duration::from_secs(2), rx.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rx.borrow().state, unbill_model::BleState::Closed);
    }

    // --- create / list ledger ---

    #[tokio::test]
    async fn service_build_info_comes_from_the_connected_channel() {
        let svc = open().await;
        assert_eq!(
            svc.service_build_info().await.unwrap().version,
            "test-service"
        );
    }

    #[tokio::test]
    async fn ble_snapshot_comes_from_the_connected_channel() {
        let svc = open().await;
        let snapshot = svc.ble_snapshot().await.unwrap();
        assert_eq!(snapshot.state, unbill_model::BleState::Disabled);
        assert!(snapshot.peers.is_empty());
    }

    #[tokio::test]
    async fn test_create_ledger_appears_in_list() {
        let svc = open().await;
        let id = svc
            .create_ledger(NewLedger {
                name: "Household".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let ledgers = svc.list_ledgers().await.unwrap();
        assert_eq!(ledgers.len(), 1);
        assert_eq!(ledgers[0].ledger_id, id);
        assert_eq!(ledgers[0].name, "Household");
        assert_eq!(ledgers[0].currency.code(), "USD");
    }

    #[tokio::test]
    async fn rename_ledger_updates_list_metadata_and_preserves_local_archive() {
        let svc = open().await;
        let id = svc
            .create_ledger(NewLedger {
                name: "Original".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        svc.set_ledger_archived(id, true).await.unwrap();
        let before = svc.ledger_emojis(id).await.unwrap();
        assert!(svc.rename_ledger(id, " ").await.is_err());
        assert_eq!(svc.ledger_emojis(id).await.unwrap(), before);
        svc.rename_ledger(id, "  Updated  ").await.unwrap();
        let ledgers = svc.list_ledgers().await.unwrap();
        assert_eq!(ledgers[0].name, "Updated");
        assert_eq!(ledgers[0].ledger_id, id);
        assert!(ledgers[0].archived);
        assert_ne!(svc.ledger_emojis(id).await.unwrap(), before);
    }

    #[tokio::test]
    async fn clone_ledger_persists_independent_history_without_peer_access() {
        let store = mem_store();
        let channel = MockAsymChannel::new(store.clone()).await;
        let svc = UnbillConsole::open(channel.clone()).await;
        let source_id = svc
            .create_ledger(NewLedger {
                name: format!("ab{}", "💸".repeat(24)),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, source_id).await;
        let now = Timestamp::from_millis(1);
        let peer = NodeId::from_seed(42);
        let mut source = svc.take_doc(source_id).await.unwrap();
        source
            .add_device(
                NewDevice {
                    node_id: peer.clone(),
                    label: unbill_model::DeviceLabel::new("Peer".into()).unwrap(),
                },
                now,
            )
            .unwrap();
        let original_id = source.add_bill(two_way_bill(101), peer, now).unwrap();
        svc.put_doc(source_id, source).await;
        let mut amendment = two_way_bill(103);
        amendment.prev = vec![original_id];
        let amended_id = svc.add_bill(source_id, amendment).await.unwrap();
        let bob = UserId::from_u128(2);
        svc.set_user_archived(source_id, bob, true).await.unwrap();
        svc.set_ledger_archived(source_id, true).await.unwrap();
        let source_fingerprint = svc.ledger_emojis(source_id).await.unwrap();

        let copy_id = svc.clone_ledger(source_id).await.unwrap();
        assert_ne!(source_id, copy_id);
        let metas = svc.list_ledgers().await.unwrap();
        assert!(
            metas
                .iter()
                .find(|m| m.ledger_id == source_id)
                .unwrap()
                .archived
        );
        let copy_meta = metas.iter().find(|m| m.ledger_id == copy_id).unwrap();
        assert!(!copy_meta.archived);
        assert_eq!(copy_meta.name, format!("ab{} (copy)", "💸".repeat(22)));
        assert_eq!(copy_meta.currency, usd());
        let mut copy = store
            .load_ledger(&copy_id.to_string())
            .await
            .unwrap()
            .unwrap();
        let copied_ledger = copy.get_ledger().unwrap();
        assert_eq!(copied_ledger.ledger_id, copy_id);
        assert_eq!(copied_ledger.name, copy_meta.name);
        assert_eq!(copied_ledger.created_at, copy_meta.created_at);
        assert_eq!(copied_ledger.devices.len(), 1);
        assert_eq!(copied_ledger.devices[0].node_id, svc.device_id());
        assert!(
            copied_ledger
                .users
                .iter()
                .find(|u| u.user_id == bob)
                .unwrap()
                .archived
        );
        assert_eq!(copied_ledger.bills.len(), 2);
        assert_eq!(copied_ledger.bills[0].id, original_id);
        assert_eq!(copied_ledger.bills[0].created_at, now);
        assert_eq!(copied_ledger.bills[0].created_by_device, svc.device_id());
        assert_eq!(copied_ledger.bills[1].prev, vec![original_id]);
        assert_eq!(copy.list_bills().unwrap().into_vec()[0].id, amended_id);
        let mut source = store
            .load_ledger(&source_id.to_string())
            .await
            .unwrap()
            .unwrap();
        assert!(
            copy.heads()
                .iter()
                .all(|head| !source.heads().contains(head))
        );
        assert_eq!(source.list_devices().unwrap().len(), 2);

        // Open another console to exercise the normal load path after persistence.
        let reloaded = UnbillConsole::open(channel).await;
        reloaded
            .set_user_archived(copy_id, bob, false)
            .await
            .unwrap();
        assert_eq!(
            reloaded.ledger_emojis(source_id).await.unwrap(),
            source_fingerprint
        );
        assert!(matches!(
            svc.clone_ledger(LedgerId::new()).await,
            Err(UnbillError::LedgerNotFound(_))
        ));
        assert_eq!(svc.list_ledgers().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn test_unknown_ledger_returns_not_found() {
        let svc = open().await;
        let result = svc
            .list_bills(LedgerId::from_string("00000000000000000000000000").unwrap())
            .await;
        assert!(matches!(result, Err(UnbillError::LedgerNotFound(_))));
    }

    // --- bills ---

    #[tokio::test]
    async fn test_add_bill_and_list() {
        let svc = open().await;
        let lid = svc
            .create_ledger(NewLedger {
                name: "Test".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid).await;
        let bill_id = svc.add_bill(lid, two_way_bill(6000)).await.unwrap();

        let bills = svc.list_bills(lid).await.unwrap();
        assert_eq!(bills.0.len(), 1);
        assert_eq!(bills.0[0].id, bill_id);
        assert_eq!(bills.0[0].amount_cents, 6000);
    }

    #[tokio::test]
    async fn test_amend_bill_supersedes_original() {
        let svc = open().await;
        let lid = svc
            .create_ledger(NewLedger {
                name: "Test".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid).await;
        let original_id = svc.add_bill(lid, two_way_bill(3000)).await.unwrap();

        let amendment_id = svc
            .add_bill(
                lid,
                NewBill {
                    amount_cents: 4000,
                    description: "Lunch".into(),
                    payers: vec![Share {
                        user_id: UserId::from_u128(1),
                        shares: 1,
                    }],
                    payees: vec![
                        Share {
                            user_id: UserId::from_u128(1),
                            shares: 1,
                        },
                        Share {
                            user_id: UserId::from_u128(2),
                            shares: 1,
                        },
                    ],
                    prev: vec![original_id],
                },
            )
            .await
            .unwrap();

        let bills = svc.list_bills(lid).await.unwrap();
        assert_eq!(bills.0.len(), 1, "original should be superseded");
        assert_eq!(bills.0[0].id, amendment_id);
        assert_eq!(bills.0[0].amount_cents, 4000);
    }

    // --- settlement ---

    #[tokio::test]
    async fn calculate_bill_split_calculates_both_sides_without_a_ledger() -> Result<()> {
        let svc = open().await;
        let mut events = svc.subscribe();
        let alice = UserId::from_u128(1);
        let bob = UserId::from_u128(2);
        let payers = vec![
            Share {
                user_id: alice,
                shares: 2,
            },
            Share {
                user_id: bob,
                shares: 1,
            },
        ];
        let payees = vec![
            Share {
                user_id: bob,
                shares: 3,
            },
            Share {
                user_id: alice,
                shares: 1,
            },
        ];

        let split: crate::service::BillSplit =
            svc.calculate_bill_split(&payers, &payees, 1200, BillId::from_u128(7))?;

        assert_eq!(split.payer_amounts, vec![(alice, 800), (bob, 400)]);
        assert_eq!(split.payee_amounts, vec![(bob, 900), (alice, 300)]);
        assert!(svc.list_ledgers().await?.is_empty());
        assert!(matches!(
            events.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
        Ok(())
    }

    #[tokio::test]
    async fn calculate_bill_split_rejects_invalid_amounts_and_either_invalid_side() {
        let svc = open().await;
        let bill_id = BillId::from_u128(7);
        let positive_weight = Share {
            user_id: UserId::from_u128(1),
            shares: 1,
        };
        let valid = vec![positive_weight.clone()];

        for amount in [i64::MIN, -2_147_483_648, 2_147_483_648, i64::MAX] {
            assert!(matches!(
                svc.calculate_bill_split(&valid, &valid, amount, bill_id),
                Err(UnbillError::Validation(_))
            ));
        }

        let zero_weight = Share {
            user_id: UserId::from_u128(2),
            shares: 0,
        };
        for invalid in [
            vec![],
            vec![zero_weight.clone()],
            vec![positive_weight, zero_weight],
        ] {
            assert!(matches!(
                svc.calculate_bill_split(&invalid, &valid, 100, bill_id),
                Err(UnbillError::Validation(_))
            ));
            assert!(matches!(
                svc.calculate_bill_split(&valid, &invalid, 100, bill_id),
                Err(UnbillError::Validation(_))
            ));
        }
    }

    #[tokio::test]
    async fn calculate_bill_split_supports_zero_and_maximum_amounts_and_weights() -> Result<()> {
        let svc = open().await;
        let bill_id = BillId::from_u128(u128::MAX);
        let payers = vec![Share {
            user_id: UserId::from_u128(1),
            shares: u32::MAX,
        }];
        let payees = vec![
            Share {
                user_id: UserId::from_u128(1),
                shares: u32::MAX,
            },
            Share {
                user_id: UserId::from_u128(2),
                shares: u32::MAX,
            },
        ];

        for total in [-i64::from(i32::MAX), 0, i64::from(i32::MAX)] {
            let split = svc.calculate_bill_split(&payers, &payees, total, bill_id)?;
            assert_eq!(split.payer_amounts, vec![(UserId::from_u128(1), total)]);
            assert_eq!(
                split
                    .payee_amounts
                    .iter()
                    .map(|(_, cents)| cents)
                    .sum::<i64>(),
                total
            );
            assert!(
                split
                    .payee_amounts
                    .iter()
                    .all(|(_, cents)| (total.min(0)..=total.max(0)).contains(cents))
            );
            assert_eq!(
                split,
                svc.calculate_bill_split(&payers, &payees, total, bill_id)?
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn calculate_bill_split_matches_saved_bill_settlement() -> Result<()> {
        let svc = open().await;
        let ledger_id = svc
            .create_ledger(NewLedger {
                name: "Rounding".into(),
                currency: usd(),
            })
            .await?;
        seed_users(&svc, ledger_id).await;
        let input = two_way_bill(101);
        let bill_id = svc.add_bill(ledger_id, input.clone()).await?;

        let split =
            svc.calculate_bill_split(&input.payers, &input.payees, input.amount_cents, bill_id)?;
        let settlement = svc.settle_ledger(ledger_id).await?;

        assert_eq!(split.payer_amounts, vec![(UserId::from_u128(1), 101)]);
        assert_eq!(
            split
                .payee_amounts
                .iter()
                .map(|(_, cents)| cents)
                .sum::<i64>(),
            101
        );
        let bob_amount = split
            .payee_amounts
            .iter()
            .find(|(id, _)| *id == UserId::from_u128(2))
            .map(|(_, cents)| *cents);
        assert_eq!(settlement.transactions.len(), 1);
        let transfer = settlement.transactions.first();
        assert_eq!(transfer.map(|t| t.from_user_id), Some(UserId::from_u128(2)));
        assert_eq!(transfer.map(|t| t.to_user_id), Some(UserId::from_u128(1)));
        assert_eq!(transfer.map(|t| t.amount_cents), bob_amount);
        Ok(())
    }

    #[tokio::test]
    async fn refund_keeps_roles_and_reverses_the_preview_in_settlement() -> Result<()> {
        let svc = open().await;
        let ledger_id = svc
            .create_ledger(NewLedger {
                name: "Refunds".into(),
                currency: usd(),
            })
            .await?;
        seed_users(&svc, ledger_id).await;
        let original = svc.add_bill(ledger_id, two_way_bill(200)).await?;
        let bill_id = BillId::from_u128(7);
        let refund = NewBill {
            prev: vec![original],
            ..two_way_bill(-101)
        };
        let split =
            svc.calculate_bill_split(&refund.payers, &refund.payees, refund.amount_cents, bill_id)?;
        let alice = UserId::from_u128(1);
        let bob = UserId::from_u128(2);
        assert_eq!(split.payer_amounts, vec![(alice, -101)]);
        assert_eq!(split.payee_amounts, vec![(alice, -50), (bob, -51)]);
        svc.add_bill_with_id(ledger_id, refund, bill_id).await?;
        let bills = svc.list_bills(ledger_id).await?;
        assert_eq!(bills.0.len(), 1);
        assert_eq!(bills.0[0].amount_cents, -101);
        assert_eq!(bills.0[0].payers[0].user_id, alice);
        let settlement = svc.settle_ledger(ledger_id).await?;
        assert_eq!(
            settlement.transactions,
            vec![settlement::Transaction {
                from_user_id: alice,
                to_user_id: bob,
                amount_cents: 51,
            }]
        );
        Ok(())
    }

    #[tokio::test]
    async fn zero_amount_amendment_preserves_history_and_clears_settlement() -> Result<()> {
        let store = mem_store();
        let channel = MockAsymChannel::new(Arc::clone(&store)).await;
        let svc = UnbillConsole::open(channel).await;
        let ledger_id = svc
            .create_ledger(NewLedger {
                name: "Corrections".into(),
                currency: usd(),
            })
            .await?;
        seed_users(&svc, ledger_id).await;

        assert!(matches!(
            svc.add_bill(
                ledger_id,
                two_way_bill(-crate::model::validation::MAX_BILL_AMOUNT_CENTS - 1),
            )
            .await,
            Err(UnbillError::Validation(_))
        ));
        assert!(matches!(
            svc.add_bill(
                ledger_id,
                two_way_bill(crate::model::validation::MAX_BILL_AMOUNT_CENTS + 1),
            )
            .await,
            Err(UnbillError::Validation(_))
        ));
        let original = svc.add_bill(ledger_id, two_way_bill(100)).await?;
        assert_eq!(svc.settle_ledger(ledger_id).await?.transactions.len(), 1);

        let replacement = svc
            .add_bill(
                ledger_id,
                NewBill {
                    prev: vec![original],
                    ..two_way_bill(0)
                },
            )
            .await?;
        let effective = svc.list_bills(ledger_id).await?;
        assert_eq!(effective.0.len(), 1);
        assert_eq!(effective.0[0].id, replacement);
        assert_eq!(effective.0[0].amount_cents, 0);
        assert_eq!(effective.0[0].prev, vec![original]);
        assert!(svc.settle_ledger(ledger_id).await?.transactions.is_empty());

        let persisted = store
            .load_ledger(&ledger_id.to_string())
            .await?
            .expect("ledger must be persisted");
        assert_eq!(persisted.list_all_bills()?.len(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn test_compute_settlement_no_bills_is_empty() {
        let svc = open().await;
        let lid = svc
            .create_ledger(NewLedger {
                name: "Empty".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid).await;
        let alice = UserId::from_u128(1);
        let s = svc.compute_settlement_for_user(alice).await.unwrap();
        assert!(s.iter().all(|g| g.transactions.is_empty()));
    }

    #[tokio::test]
    async fn test_compute_settlement_cross_ledger() {
        let svc = open().await;

        let lid1 = svc
            .create_ledger(NewLedger {
                name: "L1".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid1).await;
        svc.add_bill(lid1, two_way_bill(6000)).await.unwrap();

        let lid2 = svc
            .create_ledger(NewLedger {
                name: "L2".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid2).await;
        let bob_pays = NewBill {
            amount_cents: 2000,
            description: "Utilities".into(),
            payers: vec![Share {
                user_id: UserId::from_u128(2),
                shares: 1,
            }],
            payees: vec![
                Share {
                    user_id: UserId::from_u128(1),
                    shares: 1,
                },
                Share {
                    user_id: UserId::from_u128(2),
                    shares: 1,
                },
            ],
            prev: vec![],
        };
        svc.add_bill(lid2, bob_pays).await.unwrap();

        let alice = UserId::from_u128(1);
        let bob = UserId::from_u128(2);
        let settlements = svc.compute_settlement_for_user(alice).await.unwrap();
        assert_eq!(settlements.len(), 1);
        let s = &settlements[0];
        assert_eq!(s.currency.code(), "USD");
        // Per-ledger settlement: L1 bob→alice $30, L2 alice→bob $10.
        assert_eq!(s.transactions.len(), 2);
        let to_alice: i64 = s
            .transactions
            .iter()
            .filter(|t| t.to_user_id == alice && t.from_user_id == bob)
            .map(|t| t.amount_cents)
            .sum();
        let to_bob: i64 = s
            .transactions
            .iter()
            .filter(|t| t.to_user_id == bob && t.from_user_id == alice)
            .map(|t| t.amount_cents)
            .sum();
        assert_eq!(to_alice, 3000);
        assert_eq!(to_bob, 1000);
    }

    #[tokio::test]
    async fn test_settlement_groups_separate_currencies() {
        let svc = open().await;

        let lid_usd = svc
            .create_ledger(NewLedger {
                name: "USD ledger".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid_usd).await;
        svc.add_bill(lid_usd, two_way_bill(6000)).await.unwrap();

        let lid_eur = svc
            .create_ledger(NewLedger {
                name: "EUR ledger".into(),
                currency: Currency::from_code("EUR").unwrap(),
            })
            .await
            .unwrap();
        seed_users(&svc, lid_eur).await;
        svc.add_bill(lid_eur, two_way_bill(4000)).await.unwrap();

        let alice = UserId::from_u128(1);
        let mut settlements = svc.compute_settlement_for_user(alice).await.unwrap();

        assert_eq!(settlements.len(), 2);
        settlements.sort_by_key(|s| s.currency.code());

        let eur = &settlements[0];
        assert_eq!(eur.currency.code(), "EUR");
        assert_eq!(eur.transactions.len(), 1);
        assert_eq!(eur.transactions[0].amount_cents, 2000);

        let usd = &settlements[1];
        assert_eq!(usd.currency.code(), "USD");
        assert_eq!(usd.transactions.len(), 1);
        assert_eq!(usd.transactions[0].amount_cents, 3000);
    }

    // --- persistence round-trip ---

    #[tokio::test]
    async fn test_ledger_survives_service_restart() {
        let store = mem_store();
        let lid = {
            let channel = MockAsymChannel::new(Arc::clone(&store)).await;
            let svc = UnbillConsole::open(channel).await;
            let lid = svc
                .create_ledger(NewLedger {
                    name: "Persistent".into(),
                    currency: usd(),
                })
                .await
                .unwrap();
            seed_users(&svc, lid).await;
            svc.add_bill(lid, two_way_bill(120000)).await.unwrap();
            lid
        };
        let channel2 = MockAsymChannel::new(Arc::clone(&store)).await;
        let svc2 = UnbillConsole::open(channel2).await;
        let bills = svc2.list_bills(lid).await.unwrap();
        assert_eq!(bills.0.len(), 1);
        assert_eq!(bills.0[0].amount_cents, 120000);
    }

    #[tokio::test]
    async fn test_device_key_stable_across_restarts() {
        let store = mem_store();
        let channel1 = MockAsymChannel::new(Arc::clone(&store)).await;
        let channel2 = MockAsymChannel::new(Arc::clone(&store)).await;
        let svc1 = UnbillConsole::open(channel1).await;
        let svc2 = UnbillConsole::open(channel2).await;
        assert_eq!(svc1.device_id(), svc2.device_id());
    }

    #[tokio::test]
    async fn test_device_labels_survive_restart_and_are_ledger_scoped() {
        let store = mem_store();
        let peer = NodeId::from_seed(9);
        let channel = MockAsymChannel::new(Arc::clone(&store)).await;
        let svc = UnbillConsole::open(channel).await;
        let first = svc
            .create_ledger(NewLedger {
                name: "First".into(),
                currency: Currency::from_code("USD").unwrap(),
            })
            .await
            .unwrap();
        let second = svc
            .create_ledger(NewLedger {
                name: "Second".into(),
                currency: Currency::from_code("USD").unwrap(),
            })
            .await
            .unwrap();
        for ledger_id in [first, second] {
            svc.add_device(
                ledger_id,
                NewDevice {
                    node_id: peer.clone(),
                    label: unbill_model::DeviceLabel::new("Phone".into()).unwrap(),
                },
            )
            .await
            .unwrap();
        }
        svc.set_device_label(
            first,
            peer.clone(),
            unbill_model::DeviceLabel::new("Kitchen iPad".into()).unwrap(),
        )
        .await
        .unwrap();
        assert!(
            svc.set_device_label(
                first,
                NodeId::from_seed(99),
                unbill_model::DeviceLabel::new("Unknown".into()).unwrap()
            )
            .await
            .is_err()
        );
        assert_eq!(
            svc.list_devices(first)
                .await
                .unwrap()
                .iter()
                .find(|d| d.node_id == peer)
                .unwrap()
                .label
                .as_str(),
            "Kitchen iPad"
        );
        drop(svc);
        let svc = UnbillConsole::open(MockAsymChannel::new(Arc::clone(&store)).await).await;
        assert_eq!(
            svc.list_devices(first)
                .await
                .unwrap()
                .iter()
                .find(|d| d.node_id == peer)
                .unwrap()
                .label
                .as_str(),
            "Kitchen iPad"
        );
        assert_eq!(
            svc.list_devices(second)
                .await
                .unwrap()
                .iter()
                .find(|d| d.node_id == peer)
                .unwrap()
                .label
                .as_str(),
            "Phone"
        );
    }

    // --- create_user / list_all_users ---

    #[tokio::test]
    async fn archived_users_keep_history_and_status_is_ledger_scoped() {
        let store = mem_store();
        let svc = UnbillConsole::open(MockAsymChannel::new(store.clone()).await).await;
        let first = svc
            .create_ledger(NewLedger {
                name: "First".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let second = svc
            .create_ledger(NewLedger {
                name: "Second".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        seed_users(&svc, first).await;
        let user = svc
            .list_users(first)
            .await
            .unwrap()
            .first()
            .unwrap()
            .clone();
        svc.add_user(
            second,
            NewUser {
                user_id: user.user_id,
                display_name: user.display_name,
            },
        )
        .await
        .unwrap();
        svc.add_bill(first, two_way_bill(1200)).await.unwrap();
        let history = svc.list_bills(first).await.unwrap();
        let settlement = svc.settle_ledger(first).await.unwrap();
        let before = svc.ledger_emojis(first).await.unwrap();
        let mut events = svc.subscribe();
        svc.set_user_archived(first, user.user_id, true)
            .await
            .unwrap();
        assert!(
            matches!(events.try_recv().unwrap(), ServiceEvent::LedgerUpdated { ledger_id } if ledger_id == first.to_string())
        );
        let reopened = UnbillConsole::open(MockAsymChannel::new(store).await).await;
        assert!(
            reopened
                .list_users(first)
                .await
                .unwrap()
                .iter()
                .any(|user| user.archived)
        );
        assert!(
            svc.list_users(first)
                .await
                .unwrap()
                .iter()
                .find(|u| u.user_id == user.user_id)
                .unwrap()
                .archived
        );
        assert!(
            !svc.list_users(second)
                .await
                .unwrap()
                .first()
                .unwrap()
                .archived
        );
        assert_eq!(
            svc.list_bills(first)
                .await
                .unwrap()
                .iter()
                .map(|bill| bill.id)
                .collect::<Vec<_>>(),
            history.iter().map(|bill| bill.id).collect::<Vec<_>>()
        );
        let after = svc.settle_ledger(first).await.unwrap();
        assert_eq!(after.transactions, settlement.transactions);
        // Explicitly including archived users is allowed by the accounting layer.
        svc.add_bill(first, two_way_bill(600)).await.unwrap();
        assert_ne!(svc.ledger_emojis(first).await.unwrap(), before);
        assert!(
            svc.set_user_archived(first, UserId::from_u128(999), true)
                .await
                .is_err()
        );
        assert!(
            svc.list_users(first)
                .await
                .unwrap()
                .iter()
                .any(|u| u.archived)
        );
        svc.set_user_archived(first, user.user_id, false)
            .await
            .unwrap();
        assert!(
            svc.list_users(first)
                .await
                .unwrap()
                .iter()
                .all(|u| !u.archived)
        );
    }

    #[tokio::test]
    async fn test_create_user_appears_in_ledger() {
        let svc = open().await;
        let lid = svc
            .create_ledger(NewLedger {
                name: "Trip".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let user = svc
            .create_user(
                lid,
                NewUserName {
                    display_name: "Alice".into(),
                },
            )
            .await
            .unwrap();
        let list = svc.list_users(lid).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].user_id, user.user_id);
        assert_eq!(list[0].display_name, "Alice");
    }

    #[tokio::test]
    async fn test_list_all_users_aggregates_across_ledgers() {
        let svc = open().await;
        let lid1 = svc
            .create_ledger(NewLedger {
                name: "L1".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let lid2 = svc
            .create_ledger(NewLedger {
                name: "L2".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        svc.create_user(
            lid1,
            NewUserName {
                display_name: "Alice".into(),
            },
        )
        .await
        .unwrap();
        svc.create_user(
            lid2,
            NewUserName {
                display_name: "Bob".into(),
            },
        )
        .await
        .unwrap();
        let all = svc.list_all_users().await.unwrap();
        assert_eq!(all.len(), 2);
    }

    #[tokio::test]
    async fn test_list_all_users_deduplicates_by_user_id() {
        let svc = open().await;
        let lid1 = svc
            .create_ledger(NewLedger {
                name: "L1".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let lid2 = svc
            .create_ledger(NewLedger {
                name: "L2".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let alice = svc
            .create_user(
                lid1,
                NewUserName {
                    display_name: "Alice".into(),
                },
            )
            .await
            .unwrap();
        svc.add_user(
            lid2,
            NewUser {
                user_id: alice.user_id,
                display_name: "Alice".into(),
            },
        )
        .await
        .unwrap();
        let all = svc.list_all_users().await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].user_id, alice.user_id);
    }

    #[tokio::test]
    async fn ledger_emojis_are_stable_and_change_with_ledger_updates() {
        let svc = open().await;
        let ledger_id = svc
            .create_ledger(NewLedger {
                name: "Shared expenses".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let before = svc.ledger_emojis(ledger_id).await.unwrap();
        assert_eq!(before.split(' ').count(), 6);
        assert_eq!(svc.ledger_emojis(ledger_id).await.unwrap(), before);
        svc.create_user(
            ledger_id,
            NewUserName {
                display_name: "Alice".into(),
            },
        )
        .await
        .unwrap();
        let after = svc.ledger_emojis(ledger_id).await.unwrap();
        assert_ne!(after, before);
        assert_eq!(svc.list_users(ledger_id).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn ledger_emojis_match_the_stored_document_with_a_cold_cache() {
        let store = mem_store();
        let channel = MockAsymChannel::new(store.clone()).await;
        let svc = UnbillConsole::open(channel).await;
        let ledger_id = svc
            .create_ledger(NewLedger {
                name: "Shared expenses".into(),
                currency: usd(),
            })
            .await
            .unwrap();
        let mut stored = store
            .load_ledger(&ledger_id.to_string())
            .await
            .unwrap()
            .unwrap();
        let expected = crate::fingerprint::sha256_to_emojis(&stored.state_hash());
        svc.cache.lock().await.clear();
        assert_eq!(svc.ledger_emojis(ledger_id).await.unwrap(), expected);
        assert!(svc.cache.lock().await.contains_key(&ledger_id));
    }

    #[tokio::test]
    async fn ledger_emojis_return_an_error_for_an_unknown_ledger() {
        let svc = open().await;
        let ledger_id = LedgerId::from_u128(999);
        assert!(matches!(
            svc.ledger_emojis(ledger_id).await,
            Err(UnbillError::LedgerNotFound(id)) if id == ledger_id.to_string()
        ));
    }

    // unused import suppression
    #[allow(dead_code)]
    fn _use_bill_id(_: BillId) {}
}
