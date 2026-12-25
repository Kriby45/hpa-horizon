# HypixelPackAdaptable (HPA)

A native Horizon mod that lets resource packs change how Hypixel SkyBlock looks. It reads the packs
made for Catharsis.

Install: put the `.hmod` file in `horizon-native-mods`, turn it on in the launcher, press
**Compile**, start the game. Put the resource pack in `resourcepacks` as it is and turn it on.

What packs can change:

- items, by SkyBlock id, with the conditions and choices of the pack;
- worn armour, on players, mobs and armour stands;
- the items shown in menus, by the menu's title and slots;
- blocks, by island, area and place;
- the pack's own options, each a switch in the mod's settings. A change loads the packs again.

**Disable every pack**, in the mod's settings, turns off all resource packs and the one the server
imposes: it is still downloaded and accepted, only not shown. Items and armour whose look came from
that pack are drawn as the plain ones.

Not ported: environments (sky, fog), entity models, tooltips, text replacement, moved or hidden
parts of menus, sounds, the developer commands, updates of the menu definitions (the ones of
Catharsis beta.23 are included), the properties for gemstones, seasons, days and factions, and what
Catharsis does for other Fabric mods.

Armour that depends on the dungeon class uses your own class for every player.

## Credits

Based on [Catharsis](https://modrinth.com/mod/catharsis) 1.0.0-beta.23 (MIT) by meowdding and its
contributors, adapted: rewritten in Rust for Horizon, with a name and an icon of its own. The menu
and item definitions in `assets/hpa/repo` come from it. Its authors did not make this mod and do
not support it.

## What it asks the network

None.

Written with the help of an AI coding agent (Claude Code). Report problems in this repository.
