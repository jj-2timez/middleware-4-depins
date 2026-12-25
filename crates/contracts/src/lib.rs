use near_sdk::{AccountId, NearToken, PanicOnDefault, env, log, near, require};
use near_sdk_contract_tools::{Owner, hook::Hook, nft::*, owner::Owner};

#[derive(PanicOnDefault, Owner, NonFungibleToken)]
#[non_fungible_token(transfer_hook = "Self")]
#[near(contract_state)]
pub struct Registry {}

#[near]
impl Registry {
    #[init]
    pub fn new(metadata: ContractMetadata) -> Self {
        let mut contract = Self {};
        Owner::init(&mut contract, &env::predecessor_account_id());
        contract.set_contract_metadata(&metadata);
        contract.set_storage_balance_bounds(&StorageBalanceBounds {
            min: NearToken::from_millinear(10),
            max: None,
        });
        contract
    }

    /// Mints an IoT device NFT. Restricted to the registry owner.
    /// Any attached NEAR is deposited into `owner_id`'s NEP-145 storage balance,
    /// enabling single-transaction registration + minting.
    #[payable]
    pub fn mint_device(&mut self,device_id: TokenId,owner_id: AccountId, metadata: TokenMetadata,) {
        Self::require_owner();
        require!(!device_id.is_empty(), "device_id cannot be empty");

        if !env::attached_deposit().is_zero() {
            self.storage_deposit(Some(owner_id.clone()), None);
        }

        self.mint(&Nep171Mint::new(vec![device_id.clone()], &owner_id))
            .unwrap_or_else(|e| env::panic_str(&format!("Minting failed: {e}")));

        let storage_before_metadata = env::storage_usage();
        self.set_token_metadata_unchecked(&device_id, Some(&metadata));
        self.storage_accounting(&owner_id, storage_before_metadata)
            .unwrap_or_else(|e| env::panic_str(&format!("Storage accounting error: {e}")));
    }

    /// Burns (decommissions) an IoT device NFT. Restricted to the current token owner.
    pub fn burn_device(&mut self, device_id: TokenId) {
        let caller = env::predecessor_account_id();
        self.burn_with_metadata(&device_id, &caller)
            .unwrap_or_else(|e| env::panic_str(&format!("Burning failed: {e}")));
    }
}

impl Hook<Registry, Nep171Transfer<'_>> for Registry {
    fn hook<R>(
        contract: &mut Registry,
        transfer: &Nep171Transfer<'_>,
        f: impl FnOnce(&mut Registry) -> R,
    ) -> R {
        log!(
            "NEP-171 transfer of device {} from {} to {} (revert={})",
            transfer.token_id,
            transfer.sender_id,
            transfer.receiver_id,
            transfer.revert
        );

        let storage_usage_before = env::storage_usage();
        let r = f(contract);
        let storage_delta = env::storage_usage() as i128 - storage_usage_before as i128;
        log!("Storage delta: {} bytes", storage_delta);

        r
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use near_sdk::{test_utils::VMContextBuilder, testing_env};
    use near_sdk_contract_tools::owner::OwnerExternal;

    fn account(name: &str) -> AccountId {
        name.parse().unwrap()
    }

    fn set_context(predecessor: &AccountId, deposit: NearToken) {
        testing_env!(
            VMContextBuilder::new()
                .predecessor_account_id(predecessor.clone())
                .attached_deposit(deposit)
                .build()
        );
    }

    fn init_registry(admin: &AccountId) -> Registry {
        set_context(admin, NearToken::from_near(0));
        Registry::new(ContractMetadata::new(
            "IoT Device Registry".to_string(),
            "IOTDEV".to_string(),
            None,
        ))
    }

    fn register_storage(contract: &mut Registry, user: &AccountId) {
        set_context(user, NearToken::from_near(1));
        contract.storage_deposit(Some(user.clone()), None);
    }

    fn device_metadata(device_id: &str) -> TokenMetadata {
        TokenMetadata::new()
            .title(format!("Device {device_id}"))
            .description("IoT DePIN sensor device".to_string())
    }

    #[test]
    fn init_sets_owner_and_metadata() {
        let admin = account("admin.testnet");
        let contract = init_registry(&admin);

        assert_eq!(contract.own_get_owner(), Some(admin));
        assert_eq!(contract.nft_metadata().name, "IoT Device Registry");
        assert_eq!(contract.nft_metadata().symbol, "IOTDEV");
        assert_eq!(contract.nft_total_supply().0, 0);
        let bounds = contract.storage_balance_bounds();
        assert_eq!(bounds.min, NearToken::from_millinear(10));
        assert_eq!(bounds.max, None);
    }

    #[test]
    #[should_panic(expected = "must cover the minimum balance")]
    fn storage_deposit_below_minimum_is_rejected() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);

        set_context(&alice, NearToken::from_millinear(5));
        contract.storage_deposit(Some(alice.clone()), None);
    }

    #[test]
    fn owner_can_mint_device_nft_in_single_transaction() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);

        // No prior storage_deposit call: deposit + mint happen in one transaction.
        set_context(&admin, NearToken::from_millinear(20));
        contract.mint_device("dev-001".into(), alice.clone(), device_metadata("dev-001"));

        let token = contract.nft_token("dev-001".into()).expect("token exists");
        assert_eq!(token.owner_id, alice);
        assert_eq!(
            contract
                .token_metadata(&"dev-001".into())
                .unwrap()
                .title
                .as_deref(),
            Some("Device dev-001")
        );

        let balance = contract
            .storage_balance_of(alice.clone())
            .expect("alice registered");
        assert_eq!(balance.total, NearToken::from_millinear(20));
        assert!(balance.available < balance.total);
    }

    #[test]
    #[should_panic(expected = "must cover the minimum balance")]
    fn single_tx_mint_rejects_deposit_below_minimum() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);

        set_context(&admin, NearToken::from_millinear(5));
        contract.mint_device("dev-001".into(), alice, device_metadata("dev-001"));
    }

    #[test]
    fn owner_can_mint_device_nft() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);
        register_storage(&mut contract, &alice);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device("dev-001".into(), alice.clone(), device_metadata("dev-001"));

        let token = contract.nft_token("dev-001".into()).expect("token exists");
        assert_eq!(token.owner_id, alice);
        assert_eq!(token.token_id, "dev-001");
        assert_eq!(
            contract
                .token_metadata(&"dev-001".into())
                .unwrap()
                .title
                .as_deref(),
            Some("Device dev-001")
        );
        assert_eq!(contract.nft_total_supply().0, 1);
        assert_eq!(contract.nft_supply_for_owner(alice).0, 1);
    }

    #[test]
    #[should_panic(expected = "Owner only")]
    fn non_owner_cannot_mint_device_nft() {
        let admin = account("admin.testnet");
        let attacker = account("attacker.testnet");
        let mut contract = init_registry(&admin);
        register_storage(&mut contract, &attacker);

        set_context(&attacker, NearToken::from_near(0));
        contract.mint_device(
            "dev-001".into(),
            attacker.clone(),
            device_metadata("dev-001"),
        );
    }

    #[test]
    #[should_panic(expected = "device_id cannot be empty")]
    fn empty_device_id_is_rejected() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);
        register_storage(&mut contract, &alice);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device(String::new(), alice, device_metadata(""));
    }

    #[test]
    #[should_panic(expected = "Minting failed")]
    fn duplicate_device_id_is_rejected() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);
        register_storage(&mut contract, &alice);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device("dev-001".into(), alice.clone(), device_metadata("dev-001"));
        contract.mint_device("dev-001".into(), alice, device_metadata("dev-001"));
    }

    #[test]
    fn transfer_device_nft_to_shorter_account_id_succeeds() {
        let admin = account("admin.testnet");
        // Longer sender ID -> shorter receiver ID shrinks storage usage,
        // regression-testing the signed storage delta calculation in the transfer hook.
        let alice = account("alice_very_long_device_owner_name.testnet");
        let bob = account("bob.testnet");
        let mut contract = init_registry(&admin);

        register_storage(&mut contract, &alice);
        register_storage(&mut contract, &bob);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device("dev-001".into(), alice.clone(), device_metadata("dev-001"));

        set_context(&alice, NearToken::from_yoctonear(1));
        contract.nft_transfer(bob.clone(), "dev-001".into(), None, None);

        let token = contract.nft_token("dev-001".into()).expect("token exists");
        assert_eq!(token.owner_id, bob);
        assert_eq!(contract.nft_supply_for_owner(alice).0, 0);
        assert_eq!(contract.nft_supply_for_owner(bob).0, 1);
    }

    #[test]
    #[should_panic]
    fn transfer_fails_if_receiver_unregistered() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let unregistered = account("bob.testnet");
        let mut contract = init_registry(&admin);

        register_storage(&mut contract, &alice);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device("dev-001".into(), alice.clone(), device_metadata("dev-001"));

        set_context(&alice, NearToken::from_yoctonear(1));
        contract.nft_transfer(unregistered, "dev-001".into(), None, None);
    }

    #[test]
    fn token_owner_can_burn_device_nft() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let mut contract = init_registry(&admin);
        register_storage(&mut contract, &alice);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device("dev-001".into(), alice.clone(), device_metadata("dev-001"));

        set_context(&alice, NearToken::from_near(0));
        contract.burn_device("dev-001".into());

        assert!(contract.nft_token("dev-001".into()).is_none());
        assert_eq!(contract.nft_total_supply().0, 0);
        assert_eq!(contract.nft_supply_for_owner(alice).0, 0);
    }

    #[test]
    #[should_panic(expected = "Burning failed")]
    fn non_owner_cannot_burn_device_nft() {
        let admin = account("admin.testnet");
        let alice = account("alice.testnet");
        let bob = account("bob.testnet");
        let mut contract = init_registry(&admin);
        register_storage(&mut contract, &alice);

        set_context(&admin, NearToken::from_near(0));
        contract.mint_device("dev-001".into(), alice, device_metadata("dev-001"));

        set_context(&bob, NearToken::from_near(0));
        contract.burn_device("dev-001".into());
    }
}
