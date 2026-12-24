-- A game plays and records streams, and is nothing else to the console: a node
-- that would be an output, a microphone or a filter for everyone, or that
-- would keep an output for itself, is removed before any policy sees it.
-- Permissions cannot say this, since they are about the objects of others.

STREAMS = {
  ["Stream/Output/Audio"] = true,
  ["Stream/Input/Audio"] = true,
}

log = Log.open_topic ("s-hearth")

SimpleEventHook {
  name = "hearth/remove-nodes-of-games",
  before = "node/create-item",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
      Constraint { "client.id", "+" },
    },
  },
  execute = function (event)
    local node = event:get_subject ()
    local clients = event:get_source ():call ("get-object-manager", "client")
    local client = clients:lookup {
      Constraint { "bound-id", "=", node:get_property ("client.id"), type = "gobject" }
    }
    if client == nil or client:get_property ("pipewire.sec.socket") ~= "pipewire-games" then
      return
    end

    if STREAMS [node:get_property ("media.class")]
        and node:get_property ("node.link-group") == nil
        and not node.properties:get_boolean ("node.exclusive") then
      return
    end

    log:warning (node, "removed a node that a game may not have")
    node:request_destroy ()
    event:stop_processing ()
  end
}:register ()
