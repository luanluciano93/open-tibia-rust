local multiSkillTrainer = Action()

function multiSkillTrainer.onUse(player, item, fromPosition, target, toPosition, isHotkey)
	if not player:isPremium() then
		player:sendCancelMessage(RETURNVALUE_YOUNEEDPREMIUMACCOUNT)
		return true
	end

	if player:isPzLocked() then
		return false
	end

	player:sendOfflineTrainingDialog()
	return true
end

multiSkillTrainer:id(52963)
multiSkillTrainer:register()
