-- Auto models (see `router.rs`): a model of the routes provider that has a route for each tier
-- (planning, implementing) and answers each request with one of them. They're rows of `routes`, so
-- they share the routes' ids and names: `tiers` is a JSON object of route ids by tier name (e.g.
-- {"plan": 1, "implement": 2}), with no entries of their own; NULL for a route.
ALTER TABLE routes ADD COLUMN tiers TEXT;
