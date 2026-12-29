//! Protocol Game — game protocol implementation.
//!
//! Conversao completa de C++ `protocolgame.cpp`.
//! Estructura segue convencao do Canary C++ / TibiaTrace:
//! - opcodes.rs → Enums de opcodes C2S (ClientOpcodes) e S2C (ServerOpcodes)
//! - parse.rs   → C→S packet parsing (ProtocolGame::parsePacket)
//! - send.rs    → S→C packet sending (ProtocolGame::send*)
//!
//! Opcodes validados contra TibiaTrace ClientOpcodes.hpp / ServerOpcodes.hpp.
//! Branches oldProtocol IGNORADAS — somente protocolo mais recente (15.23+).

pub mod character_pages;
pub mod opcodes;
pub mod parse;
pub mod send;
pub mod skills;
pub mod task_board;
pub mod view_context;

pub use opcodes::{ClientOpcodes, ServerOpcodes};
pub use parse::{parse_packet, GamePacket, InspectionData};
pub use view_context::{PlayerViewContext, WorldType};

#[cfg(test)]
mod tests {
    //! Smoke tests that the public re-exports point at types/values from the
    //! intended submodules and are usable by name. These guard against a
    //! refactor accidentally moving an export to a different path.

    use super::*;
    use std::any::TypeId;

    #[test]
    fn reexport_client_opcodes_is_from_opcodes_module() {
        // Constructing a known opcode by name proves the path resolves.
        let v: ClientOpcodes = ClientOpcodes::ClientPing;
        assert_eq!(v as u8, 0x1D);
    }

    #[test]
    fn reexport_server_opcodes_is_from_opcodes_module() {
        let v: ServerOpcodes = ServerOpcodes::ServerPingBack;
        assert_eq!(v as u8, 0x1D);
    }

    #[test]
    fn reexport_player_view_context_is_constructible() {
        // PlayerViewContext does not impl Default — but `new` is the public ctor.
        let ctx = PlayerViewContext::new(1, 1);
        assert!(!ctx.is_access_player());
        assert!(!ctx.viewer_wearing_support_outfit());
    }

    #[test]
    fn reexport_world_type_default_is_pvp() {
        // WorldType impls Default with `Pvp` as the variant.
        let wt: WorldType = Default::default();
        assert_eq!(wt, WorldType::Pvp);
        assert_eq!(wt.as_u8(), 0);
    }

    #[test]
    fn reexport_inspection_data_path_resolves() {
        // Type name resolves; we only assert it's a distinct type.
        assert_ne!(TypeId::of::<InspectionData>(), TypeId::of::<u8>());
    }

    #[test]
    fn submodules_are_publicly_accessible() {
        // Verify each public submodule path is reachable as a module.
        let _ = std::mem::size_of::<super::opcodes::ClientOpcodes>();
        let _ = std::mem::size_of::<super::view_context::PlayerViewContext>();
    }

    #[test]
    fn client_opcodes_and_server_opcodes_are_distinct_types() {
        assert_ne!(
            TypeId::of::<ClientOpcodes>(),
            TypeId::of::<ServerOpcodes>(),
            "client/server opcodes must be distinct enums"
        );
    }

    #[test]
    fn world_type_is_copy_via_reexport() {
        let wt = WorldType::NoPvp;
        let copy = wt;
        assert_eq!(copy.as_u8(), 1);
        // wt still usable (Copy)
        assert_eq!(wt.as_u8(), 1);
    }

    #[test]
    fn parse_packet_function_is_reachable() {
        // Just check the function pointer exists; full behaviour covered in parse.rs.
        let _: fn(&mut crate::network::NetworkMessage) -> _ = parse_packet;
    }
}
