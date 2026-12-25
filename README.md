# Catharsis (unofficial)

A native Horizon port of [Catharsis](https://modrinth.com/mod/catharsis) 1.0.0-beta.23 (MIT): it lets
resource packs made for Catharsis change how Hypixel SkyBlock looks. It is not made or supported by
the Catharsis team.

Install: put `catharsis.hmod` in `horizon-native-mods`, turn it on in the launcher, press
**Compile**, start the game. Put the resource pack in `resourcepacks` as it is and turn it on.

What packs can change:

- items, by SkyBlock id, with the conditions and choices of Catharsis;
- worn armour, on players, mobs and armour stands;
- the items shown in menus, by the menu's title and slots;
- blocks, by island, area and place;
- the pack's own options, each a switch in the mod's settings. A change loads the packs again.

**Disable every pack**, in the mod's settings, turns off all resource packs and the one the server
imposes: it is still downloaded and accepted, only not shown. Items and armour whose look came from
that pack are drawn as the plain ones.

Not ported: environments (sky, fog), entity models, tooltips, text replacement, moved or hidden
parts of menus, sounds, the developer commands, updates of the menu definitions (the ones of
beta.23 are included), the properties for gemstones, seasons, days and factions, and what
Catharsis does for other Fabric mods.

Armour that depends on the dungeon class uses your own class for every player.

## What it asks the network

None.

Written with the help of an AI coding agent (Claude Code). Report problems in this repository.
