-- /test_unlock_mount <mount_id>
--
-- Grant ownership of a mount to the caller for the `tools/test_harness`
-- integration test suite. Used to pin pre-state for cosmetics cases
-- that need a pre-owned mount (e.g. cosmetics/21_toggle_mount_off).
--
-- Cross-server API surface:
--   * Canary C++  : player:addMount(id) → Player::tameMount (real).
--   * canary-rust : player:addMount(id) → refs.rs set_player_mount
--                    via PSTRG_MOUNTS_RANGE_START bitmask storage.
--
-- KNOWN GAP (canary-rust): GameWorld::handle_toggle_mount reads
-- `player.unlocked_mounts: HashSet<u16>` (game.rs:4940), which is
-- NOT populated by the Lua addMount binding (Rust's binding writes
-- only to the bitmask storage path). So on Rust, ToggleMount remains
-- a no-op even after this talkaction succeeds. On Canary the tame is
-- effective end-to-end. The cosmetics test therefore DIVERGES — see
-- tools/test_harness/promotion_notes/cosmetics_charm_boss.md for the
-- full BLOCKED notes.

local testUnlockMount = TalkAction("/test_unlock_mount")

function testUnlockMount.onSay(player, words, param)
	if not player:getGroup():getAccess() then
		return false
	end

	logCommand(player, words, param)

	local mountId = tonumber(param)
	if not mountId or mountId < 1 then
		player:sendCancelMessage("Usage: /test_unlock_mount <mount_id>")
		return true
	end

	player:addMount(mountId)
	return true
end

testUnlockMount:separator(" ")
testUnlockMount:groupType("gamemaster")
testUnlockMount:register()
