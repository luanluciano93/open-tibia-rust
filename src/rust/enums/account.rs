//! Account-related enums.

/// Account type. Values match C++ AccountType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AccountType {
    None = 0,
    Normal = 1,
    Tutor = 2,
    SeniorTutor = 3,
    Gamemaster = 4,
    CommunityManager = 5,
    God = 6,
}

/// Group type. Values match C++ GroupType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GroupType {
    None = 0,
    Normal = 1,
    Tutor = 2,
    SeniorTutor = 3,
    Gamemaster = 4,
    CommunityManager = 5,
    God = 6,
}

/// Coin type. Values match C++ CoinType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CoinType {
    Normal = 1,
    Tournament = 2,
    Transferable = 3,
}

/// Coin transaction type. Values match C++ CoinTransactionType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CoinTransactionType {
    Add = 1,
    Remove = 2,
}

/// Account errors. Values match C++ AccountErrors_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AccountError {
    Ok = 0,
    Storage = 1,
    RemoveCoins = 2,
    InvalidLastDay = 3,
    LoadingAccount = 4,
    NotInitialized = 5,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_type_and_group_type_alignment() {
        // AccountType e GroupType compartilham mesmo enum no C++
        assert_eq!(AccountType::None as u8, GroupType::None as u8);
        assert_eq!(AccountType::Normal as u8, GroupType::Normal as u8);
        assert_eq!(AccountType::Tutor as u8, GroupType::Tutor as u8);
        assert_eq!(AccountType::SeniorTutor as u8, GroupType::SeniorTutor as u8);
        assert_eq!(AccountType::Gamemaster as u8, GroupType::Gamemaster as u8);
        assert_eq!(
            AccountType::CommunityManager as u8,
            GroupType::CommunityManager as u8
        );
        assert_eq!(AccountType::God as u8, GroupType::God as u8);
    }

    #[test]
    fn account_type_repr_values() {
        assert_eq!(AccountType::None as u8, 0);
        assert_eq!(AccountType::Normal as u8, 1);
        assert_eq!(AccountType::God as u8, 6);
    }

    #[test]
    fn coin_type_repr_values() {
        assert_eq!(CoinType::Normal as u8, 1);
        assert_eq!(CoinType::Tournament as u8, 2);
        assert_eq!(CoinType::Transferable as u8, 3);
    }

    #[test]
    fn coin_transaction_type_values() {
        assert_eq!(CoinTransactionType::Add as u8, 1);
        assert_eq!(CoinTransactionType::Remove as u8, 2);
    }

    #[test]
    fn account_error_full_range() {
        assert_eq!(AccountError::Ok as u8, 0);
        assert_eq!(AccountError::Storage as u8, 1);
        assert_eq!(AccountError::NotInitialized as u8, 5);
    }

    #[test]
    fn account_error_clone_copy_eq() {
        let a = AccountError::Storage;
        let b = a;
        assert_eq!(a, b);
        assert_eq!(a.clone(), b);
        assert_ne!(AccountError::Ok, AccountError::Storage);
    }
}
