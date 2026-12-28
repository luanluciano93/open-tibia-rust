//! Network and protocol-related enums.

/// Connection state. Values match C++ ConnectionState_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ConnectionState {
    Open = 0,
    Identifying = 1,
    Readings = 2,
    Closed = 3,
}

/// Checksum method. Values match C++ ChecksumMethods_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ChecksumMethod {
    None = 0,
    Adler32 = 1,
    Sequence = 2,
}

/// Session end reason. Values match C++ SessionEndInformations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SessionEnd {
    Logout = 0,
    Unknown2 = 1,
    ForceClose = 2,
    Unknown3 = 3,
}

/// Client operating system. Values match C++ OperatingSystem_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OperatingSystem {
    None = 0,
    Linux = 1,
    Windows = 2,
    Flash = 3,
    NewLinux = 4,
    NewWindows = 5,
    NewMac = 6,
    OtClientLinux = 10,
    OtClientWindows = 11,
    OtClientMac = 12,
    OtClientV8Linux = 20,
    OtClientV8Windows = 21,
    OtClientV8Mac = 22,
    OtClientV8Android = 23,
    OtClientV8Ios = 24,
    OtClientV8Web = 25,
}

/// Server status request flags. Values match C++ RequestedInfo_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum RequestedInfo {
    BasicServerInfo = 1,
    OwnerServerInfo = 2,
    MiscServerInfo = 4,
    PlayersInfo = 8,
    MapInfo = 16,
    ExtPlayersInfo = 32,
    PlayerStatusInfo = 64,
    ServerSoftwareInfo = 128,
}

/// Resource types. Values match C++ Resource_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Resource {
    Bank = 0,
    InventoryMoney = 1,
    /// The client only shows the guild bank after receiving this one.
    GuildBank = 2,
    PreyCards = 10,
    TaskHunting = 50,
    /// Money of the NPCs that do not trade in gold.
    NpcTradeCurrency = 60,
    ForgeDust = 70,
    ForgeSliver = 71,
    ForgeCores = 72,
    LunarAscensionOrbs = 73,
    LesserGems = 81,
    RegularGems = 82,
    GreaterGems = 83,
    LesserFragment = 84,
    GreaterFragment = 85,
    BountyPoints = 86,
    SoulSealsPoints = 87,
}

impl Resource {
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Bank,
            1 => Self::InventoryMoney,
            2 => Self::GuildBank,
            10 => Self::PreyCards,
            50 => Self::TaskHunting,
            60 => Self::NpcTradeCurrency,
            70 => Self::ForgeDust,
            71 => Self::ForgeSliver,
            72 => Self::ForgeCores,
            73 => Self::LunarAscensionOrbs,
            81 => Self::LesserGems,
            82 => Self::RegularGems,
            83 => Self::GreaterGems,
            84 => Self::LesserFragment,
            85 => Self::GreaterFragment,
            86 => Self::BountyPoints,
            87 => Self::SoulSealsPoints,
            _ => return None,
        })
    }
}

/// Stash actions. Values match C++ Stash_Actions_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StashAction {
    StowItem = 0,
    StowContainer = 1,
    StowStack = 2,
    Withdraw = 3,
}

/// Inspect object type. Values match C++ InspectObjectType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InspectObjectType {
    NormalObject = 0,
    NpcTrade = 1,
    PlayerTrade = 2,
    Cyclopedia = 3,
    Proficiency = 4,
}

/// Map mark types. Values match C++ MapMark_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MapMark {
    Tick = 0,
    Question = 1,
    Exclamation = 2,
    Star = 3,
    Cross = 4,
    Temple = 5,
    Kiss = 6,
    Shovel = 7,
    Sword = 8,
    Flag = 9,
    Lock = 10,
    Bag = 11,
    Skull = 12,
    Dollar = 13,
    RedNorth = 14,
    RedSouth = 15,
    RedEast = 16,
    RedWest = 17,
    GreenNorth = 18,
    GreenSouth = 19,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_state_values() {
        assert_eq!(ConnectionState::Open as u8, 0);
        assert_eq!(ConnectionState::Identifying as u8, 1);
        assert_eq!(ConnectionState::Readings as u8, 2);
        assert_eq!(ConnectionState::Closed as u8, 3);
    }

    #[test]
    fn checksum_method_values() {
        assert_eq!(ChecksumMethod::None as u8, 0);
        assert_eq!(ChecksumMethod::Adler32 as u8, 1);
        assert_eq!(ChecksumMethod::Sequence as u8, 2);
    }

    #[test]
    fn session_end_values() {
        assert_eq!(SessionEnd::Logout as u8, 0);
        assert_eq!(SessionEnd::Unknown2 as u8, 1);
        assert_eq!(SessionEnd::ForceClose as u8, 2);
        assert_eq!(SessionEnd::Unknown3 as u8, 3);
    }

    #[test]
    fn operating_system_known_values() {
        assert_eq!(OperatingSystem::None as u8, 0);
        assert_eq!(OperatingSystem::Linux as u8, 1);
        assert_eq!(OperatingSystem::Windows as u8, 2);
        assert_eq!(OperatingSystem::OtClientLinux as u8, 10);
        assert_eq!(OperatingSystem::OtClientV8Web as u8, 25);
    }

    #[test]
    fn requested_info_bitflag_values() {
        // Estes sao bitflags pow2 — confirmar o padrao
        assert_eq!(RequestedInfo::BasicServerInfo as u16, 1);
        assert_eq!(RequestedInfo::OwnerServerInfo as u16, 2);
        assert_eq!(RequestedInfo::MiscServerInfo as u16, 4);
        assert_eq!(RequestedInfo::PlayersInfo as u16, 8);
        assert_eq!(RequestedInfo::MapInfo as u16, 16);
        assert_eq!(RequestedInfo::ExtPlayersInfo as u16, 32);
        assert_eq!(RequestedInfo::PlayerStatusInfo as u16, 64);
        assert_eq!(RequestedInfo::ServerSoftwareInfo as u16, 128);
    }

    #[test]
    fn resource_known_values() {
        assert_eq!(Resource::Bank as u8, 0);
        assert_eq!(Resource::PreyCards as u8, 10);
        assert_eq!(Resource::TaskHunting as u8, 50);
        assert_eq!(Resource::ForgeDust as u8, 70);
        assert_eq!(Resource::SoulSealsPoints as u8, 87);
        for value in 0..=u8::MAX {
            if let Some(resource) = Resource::from_u8(value) {
                assert_eq!(resource as u8, value);
            }
        }
        assert_eq!(Resource::from_u8(0x49), Some(Resource::LunarAscensionOrbs));
    }

    #[test]
    fn stash_action_full_range() {
        assert_eq!(StashAction::StowItem as u8, 0);
        assert_eq!(StashAction::StowContainer as u8, 1);
        assert_eq!(StashAction::StowStack as u8, 2);
        assert_eq!(StashAction::Withdraw as u8, 3);
    }

    #[test]
    fn inspect_object_type_full_range() {
        assert_eq!(InspectObjectType::NormalObject as u8, 0);
        assert_eq!(InspectObjectType::Proficiency as u8, 4);
    }

    #[test]
    fn map_mark_full_range() {
        assert_eq!(MapMark::Tick as u8, 0);
        assert_eq!(MapMark::Dollar as u8, 13);
        assert_eq!(MapMark::GreenSouth as u8, 19);
    }

    #[test]
    fn copy_clone_eq_consistency_for_network_enums() {
        let a = OperatingSystem::OtClientV8Web;
        let b = a;
        assert_eq!(a, b);
        assert_eq!(a.clone(), b);
        assert_ne!(OperatingSystem::Linux, OperatingSystem::Windows);
    }
}
