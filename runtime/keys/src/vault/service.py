# Invoked only by SystemStore with private stdin and stdout. No prompts.
import json
import sys
import gi
gi.require_version("Secret", "1")
from gi.repository import Secret

op, group, slot, target, value = json.load(sys.stdin)
service = Secret.Service.get_sync(Secret.ServiceFlags.OPEN_SESSION, None)
collection = Secret.Collection.for_alias_sync(service, "default", Secret.CollectionFlags.NONE, None)
if collection is None:
    sys.exit(1)
if collection.get_locked():
    sys.exit(2)
schema = Secret.Schema.new("org.xloom.Vault", Secret.SchemaFlags.NONE,
                           {"group": Secret.SchemaAttributeType.STRING,
                            "slot": Secret.SchemaAttributeType.STRING,
                            "target": Secret.SchemaAttributeType.STRING})
attrs = {"group": group, "slot": slot}
items = collection.search_sync(schema, attrs, Secret.SearchFlags.ALL, None)
if op == "create":
    if items:
        sys.exit(4)
    attrs["target"] = target
    data = Secret.Value.new(value, -1, "text/plain")
    Secret.Item.create_sync(collection, schema, attrs, "X vault", data, Secret.ItemCreateFlags.NONE, None)
else:
    if not items:
        sys.exit(3)
    if len(items) != 1 or items[0].get_attributes().get("target") != target:
        sys.exit(5)
    item = items[0]
    if item.get_locked():
        sys.exit(2)
    if op == "discard":
        item.delete_sync(None)
    elif op == "read":
        item.load_secret_sync(None)
        sys.stdout.write(item.get_secret().get_text())
    else:
        sys.exit(5)
