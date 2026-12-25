# How it's made, and where AI comes in

Alright, I know I probably should have been more upfront about this in earlier versions of this repo. I know it matters a lot to people, so here we are.

**The code is written with AI.**

I make Duotone with Claude, an AI coding assistant. I decide what goes in, how it plays and how it should look.

Claude writes most of the code, the tools and the docs, and it drafts some of the in-game text. I test everything and change what's wrong. That's how one person like me can build an engine, co-op and the new menus in a short time.

**Art.** Every Pokémon sprite in Duotone is drawn by people: the Smogon Sprite Project artists, or Game Freak themselves. Some items, models and menu art are placeholders made with AI, and human artists will replace them. **My commitment is that all the art will come from people.**

**UI and UX.** I sketch every screen myself. Then the AI builds it, and we go through versions until I find something that helps the player and suits the hack's art direction.

**One AI tool touches sprites.** The DS can't play a GIF. It plays a sprite as pieces that move. So
for the Gen 6+ Pokémon I trained a small model, on Black 2's own sprites, that cuts an artist's
animated sprite into those pieces. It doesn't draw anything or change the motion: what you see is
the artist's frames. The model and its training data aren't shared.

**Some sprites aren't animated yet.** 107 Pokémon and forms still have a still picture on at least
one side (74 on both, 33 on the back only), mostly Megas and forms. Until they get proper animations, I've coded in a little idle wiggle for them (a sway and
a hop, or a hover for the ones that fly) so they still fit the game. That's a plain script, not AI.

<details>
<summary><b>Still sprites, waiting for animations</b></summary>

**Front and back:** Chespin, Delphox, Frogadier, Bunnelby, Diggersby, Gogoat, Furfrou, Espurr, Meowstic, Doublade, Aromatisse, Barbaracle, Skrelp, Heliolisk, Aurorus, Hawlucha, Pumpkaboo, Gourgeist, Xerneas, Venusaur Mega, Charizard Mega Y, Blastoise Mega, Pidgeot Mega, Pikachu Cosplay, Pikachu Rock Star, Pikachu Ph.D., Pikachu Pop Star, Pikachu Belle, Pikachu Libre, Slowbro Mega, Gengar Mega, Kangaskhan Mega, Pinsir Mega, Gyarados Mega, Aerodactyl Mega, Heracross Mega, Houndoom Mega, Sceptile Mega, Swampert Mega, Sableye Mega, Aggron Mega, Sharpedo Mega, Camerupt Mega, Altaria Mega, Metagross Mega, Lopunny Mega, Gallade Mega, Audino Mega, Floette Yellow, Floette Orange, Floette Blue, Floette White, Floette Eternal, Florges Orange, Florges Yellow, Florges Blue, Florges White, Furfrou Heart, Furfrou Star, Furfrou Diamond, Furfrou Debutante, Furfrou Matron, Furfrou Dandy, Furfrou La Reine, Furfrou Kabuki, Furfrou Pharaoh, Meowstic Female, Pumpkaboo Small, Pumpkaboo Large, Pumpkaboo Super, Gourgeist Small, Gourgeist Large, Gourgeist Super, Diancie Mega.

**Back only** (the front is animated): Greninja, Flabébé, Floette, Slurpuff, Inkay, Dragalge, Goodra, Noivern, Yveltal, Hoopa, Volcanion, Charizard Mega X, Beedrill Mega, Alakazam Mega, Mewtwo Mega X, Mewtwo Mega Y, Steelix Mega, Blaziken Mega, Medicham Mega, Manectric Mega, Banette Mega, Salamence Mega, Latias Mega, Latios Mega, Kyogre Primal, Groudon Primal, Rayquaza Mega, Flabébé Yellow, Flabébé Orange, Flabébé Blue, Flabébé White, Xerneas (1), Hoopa Unbound.

</details>

<img src="../.github/readme/divider.svg" alt="" width="100%">

> [!IMPORTANT]
> **If AI code is truly a problem for you, Duotone probably isn't for you.** That's fair, and I get
> it.
>
> If you can look past that, look at how I design the game: a modern take on Gen 5, built around
> Double Battles, co-op and Pokémon worth hunting. Then this is for you.
>
> **It won't be slop.** I promise that. I'm trying my best to make it as good as it can be, and
> coded as well as it can be, even though an AI writes the code.

<img src="../.github/readme/divider.svg" alt="" width="100%">

Ask me anything about it on the [Discord](https://discord.gg/HnuRVJq9V).
