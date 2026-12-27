local present = Action()

function present.onUse(player, item, fromPosition, itemEx, toPosition)
	if not player then
		return false
	end
	if item.itemid == 12171 then
		if itemEx.itemid == 12172 then
			if player:getStorageValue(Storage.Quest.U8_7.RottinWoodAndTheMarriedMen.Mission03) == 1 then
				item:remove(1)
				local itemExObj = Item(itemEx.uid)
				if itemExObj then
					itemExObj:remove(1)
				end
				player:addItem(12173, 1)
			end
		end
	end
	return true
end

present:id(12171)
present:register()
