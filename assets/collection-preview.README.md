# Collections preview fixture

`collection-preview.json` contains map metadata and play counts from the project author's public osu! profile, Mezo-. It is a fixed design-demo snapshot of 433 played difficulties, not the current user's history. The `recovered` flags identify two sample mapsets used to demonstrate a recovery-session collection.

The preview reads this embedded fixture locally. It does not request profile history, export collections, or write to game databases. The main recovery workflow continues to use the profile entered by the user.
