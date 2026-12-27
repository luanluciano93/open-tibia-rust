local removeEmptyParcelsEvent = CreatureEvent("RemoveEmptyParcelsOnLogin")

function removeEmptyParcelsEvent.onLogin(player)
	-- getStoreInbox may return nil OR a userdata whose getItems is not yet
	-- bound (fresh accounts / stress test bots). Wrap in pcall to avoid
	-- spamming errors at every login.
	local inbox = player:getStoreInbox()
	if not inbox or type(inbox.getItems) ~= "function" then
		return true
	end
	local ok, items = pcall(inbox.getItems, inbox, true)
	if not ok or not items then
		return true
	end

	local emptyParcelsToRemove = {}
	for _, parcel in ipairs(items) do
		if parcel:getId() == ITEM_PARCEL_STAMPED and parcel:getEmptySlots() == 10 then
			table.insert(emptyParcelsToRemove, parcel)
		end
	end

	if #emptyParcelsToRemove > 0 then
		for _, parcel in pairs(emptyParcelsToRemove) do
			parcel:remove()
		end
		player:sendTextMessage(MESSAGE_EVENT_ADVANCE, #emptyParcelsToRemove .. " empty parcels were removed from your store inbox!")
	end
	return true
end

removeEmptyParcelsEvent:register()
