CREATE TYPE "public"."collection_tier" AS ENUM('HOUSE', 'PROJECT', 'PREMIUM');--> statement-breakpoint
CREATE TYPE "public"."disposition" AS ENUM('BURN', 'KEEP');--> statement-breakpoint
CREATE TYPE "public"."event_kind" AS ENUM('LOCK_CREATED', 'NFT_MINTED', 'REVEALED', 'TRANSFERRED', 'REDEEMED', 'NFT_FINALIZED', 'LISTED', 'DELISTED', 'SOLD', 'OFFER_MADE', 'OFFER_CANCELLED', 'OFFER_ACCEPTED', 'COUPON_CLAIMED', 'COLLECTION_CREATED', 'CONFIG_FROZEN', 'ADMIN_ACTION');--> statement-breakpoint
CREATE TYPE "public"."financial_tier" AS ENUM('BRONZE', 'SILVER', 'GOLD', 'DIAMOND');--> statement-breakpoint
CREATE TYPE "public"."listing_status" AS ENUM('OPEN', 'SOLD', 'CANCELLED', 'INVALID');--> statement-breakpoint
CREATE TYPE "public"."product_kind" AS ENUM('TOKEN_LOCK', 'LP_CPMM', 'LP_CLMM');--> statement-breakpoint
CREATE TYPE "public"."rarity_band" AS ENUM('COMMON', 'RARE', 'EPIC', 'LEGENDARY', 'MYTHIC');--> statement-breakpoint
CREATE TYPE "public"."reveal_status" AS ENUM('PENDING_REVEAL', 'REVEALED');--> statement-breakpoint
CREATE TYPE "public"."stored_status" AS ENUM('ACTIVE', 'REDEEMED');--> statement-breakpoint
CREATE TYPE "public"."supply_model" AS ENUM('OPEN', 'CAPPED');--> statement-breakpoint
CREATE TABLE "chains" (
	"id" smallint PRIMARY KEY NOT NULL,
	"name" text NOT NULL,
	"kind" text NOT NULL,
	"explorer" text NOT NULL,
	"active" boolean DEFAULT false NOT NULL,
	CONSTRAINT "chains_name_unique" UNIQUE("name")
);
--> statement-breakpoint
CREATE TABLE "collection_stats" (
	"collection_id" text PRIMARY KEY NOT NULL,
	"minted_count" integer DEFAULT 0 NOT NULL,
	"listed_count" integer DEFAULT 0 NOT NULL,
	"owner_count" integer DEFAULT 0 NOT NULL,
	"floor_lamports" bigint,
	"best_offer_lamports" bigint,
	"volume_24h" bigint DEFAULT 0 NOT NULL,
	"volume_7d" bigint DEFAULT 0 NOT NULL,
	"volume_all" bigint DEFAULT 0 NOT NULL,
	"sales_24h" integer DEFAULT 0 NOT NULL,
	"median_deviation_bps" integer,
	"par_total" numeric(39, 0) DEFAULT 0 NOT NULL,
	"refreshed_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "collections" (
	"id" text PRIMARY KEY NOT NULL,
	"chain_id" smallint DEFAULT 1 NOT NULL,
	"token_mint" text NOT NULL,
	"core_collection" text,
	"tier" "collection_tier" NOT NULL,
	"supply_model" "supply_model" DEFAULT 'OPEN' NOT NULL,
	"max_supply" integer,
	"name" text NOT NULL,
	"symbol" text NOT NULL,
	"description" text,
	"banner_url" text,
	"avatar_url" text,
	"royalty_bps" smallint DEFAULT 250 NOT NULL,
	"active" boolean DEFAULT true NOT NULL,
	"created_slot" bigint NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "collections_core_collection_unique" UNIQUE("core_collection"),
	CONSTRAINT "capped_needs_supply" CHECK ("collections"."supply_model" <> 'CAPPED' OR "collections"."max_supply" IS NOT NULL),
	CONSTRAINT "open_has_no_supply" CHECK ("collections"."supply_model" <> 'OPEN' OR "collections"."max_supply" IS NULL),
	CONSTRAINT "royalty_range" CHECK ("collections"."royalty_bps" BETWEEN 0 AND 1000)
);
--> statement-breakpoint
CREATE TABLE "generation_commitments" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "generation_commitments_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"collection_id" text NOT NULL,
	"version" integer NOT NULL,
	"trait_config_hash" text NOT NULL,
	"rarity_table_hash" text NOT NULL,
	"rarity_table" jsonb NOT NULL,
	"tier_thresholds" jsonb NOT NULL,
	"generator_hash" text NOT NULL,
	"generator_version" integer NOT NULL,
	"algorithm" text NOT NULL,
	"merkle_root" text,
	"frozen_slot" bigint NOT NULL,
	"frozen_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "grid_items" (
	"asset" text PRIMARY KEY NOT NULL,
	"chain_id" smallint DEFAULT 1 NOT NULL,
	"collection_id" text NOT NULL,
	"token_mint" text NOT NULL,
	"token_symbol" text NOT NULL,
	"stored_status" "stored_status" NOT NULL,
	"unlock_ts" bigint NOT NULL,
	"product" "product_kind" NOT NULL,
	"amount_received" numeric(39, 0) NOT NULL,
	"par_lamports" bigint,
	"financial_tier" "financial_tier" NOT NULL,
	"rarity_band" "rarity_band",
	"rank" integer,
	"reveal_status" "reveal_status" NOT NULL,
	"owner" text NOT NULL,
	"image_url" text,
	"seq" bigint,
	"listing_id" bigint,
	"price_lamports" bigint,
	"listed_at_slot" bigint,
	"deviation_bps" integer,
	"last_sale_lamports" bigint,
	"updated_slot" bigint NOT NULL
);
--> statement-breakpoint
CREATE TABLE "indexer_state" (
	"stream" text PRIMARY KEY NOT NULL,
	"last_slot" bigint NOT NULL,
	"last_signature" text,
	"finalized_slot" bigint NOT NULL,
	"lag_slots" integer DEFAULT 0 NOT NULL,
	"healthy" boolean DEFAULT true NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "listings" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "listings_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"asset" text NOT NULL,
	"seller" text NOT NULL,
	"escrow_pda" text NOT NULL,
	"price_lamports" bigint NOT NULL,
	"status" "listing_status" DEFAULT 'OPEN' NOT NULL,
	"created_slot" bigint NOT NULL,
	"closed_slot" bigint,
	"created_sig" text NOT NULL,
	"closed_sig" text,
	CONSTRAINT "price_positive" CHECK ("listings"."price_lamports" > 0)
);
--> statement-breakpoint
CREATE TABLE "nfts" (
	"asset" text PRIMARY KEY NOT NULL,
	"chain_id" smallint DEFAULT 1 NOT NULL,
	"collection_id" text NOT NULL,
	"owner" text NOT NULL,
	"commitment_id" bigint,
	"reveal_status" "reveal_status" DEFAULT 'PENDING_REVEAL' NOT NULL,
	"rarity_band" "rarity_band",
	"seq" bigint,
	"vrf_request" text,
	"roll" integer,
	"applicable_bps" smallint,
	"draw_attempts" smallint DEFAULT 0 NOT NULL,
	"rarity_score" text,
	"rank" integer,
	"traits" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"image_url" text,
	"metadata_uri" text,
	"is_frozen" boolean DEFAULT false NOT NULL,
	"burned" boolean DEFAULT false NOT NULL,
	"updated_slot" bigint NOT NULL,
	CONSTRAINT "revealed_has_band" CHECK ("nfts"."reveal_status" <> 'REVEALED' OR "nfts"."rarity_band" IS NOT NULL)
);
--> statement-breakpoint
CREATE TABLE "positions" (
	"position_pda" text PRIMARY KEY NOT NULL,
	"asset" text NOT NULL,
	"chain_id" smallint DEFAULT 1 NOT NULL,
	"collection_id" text NOT NULL,
	"token_mint" text NOT NULL,
	"product" "product_kind" NOT NULL,
	"amount_received" numeric(39, 0) NOT NULL,
	"unlock_ts" bigint NOT NULL,
	"created_ts" bigint NOT NULL,
	"financial_tier" "financial_tier" NOT NULL,
	"stored_status" "stored_status" DEFAULT 'ACTIVE' NOT NULL,
	"disposition" "disposition",
	"redeemed_ts" bigint,
	"redeemed_amount" numeric(39, 0),
	"original_depositor" text NOT NULL,
	"vault_ata" text NOT NULL,
	"amm_program" text,
	"amm_pool" text,
	"amm_position_nft" text,
	"tick_lower" integer,
	"tick_upper" integer,
	"coupon_accrued" numeric(39, 0) DEFAULT 0 NOT NULL,
	"created_slot" bigint NOT NULL,
	"updated_slot" bigint NOT NULL,
	"first_sig" text NOT NULL,
	CONSTRAINT "positions_asset_unique" UNIQUE("asset"),
	CONSTRAINT "amount_positive" CHECK ("positions"."amount_received" > 0),
	CONSTRAINT "redeemed_coherent" CHECK (("positions"."stored_status" = 'REDEEMED') = ("positions"."redeemed_ts" IS NOT NULL)),
	CONSTRAINT "redeemed_has_amount" CHECK ("positions"."stored_status" <> 'REDEEMED' OR "positions"."redeemed_amount" IS NOT NULL),
	CONSTRAINT "lp_fields" CHECK (("positions"."product" = 'TOKEN_LOCK') = ("positions"."amm_program" IS NULL)),
	CONSTRAINT "coupon_only_clmm" CHECK ("positions"."product" = 'LP_CLMM' OR "positions"."coupon_accrued" = 0)
);
--> statement-breakpoint
CREATE TABLE "slot_gaps" (
	"stream" text NOT NULL,
	"from_slot" bigint NOT NULL,
	"to_slot" bigint NOT NULL,
	"filled" boolean DEFAULT false NOT NULL,
	"detected_at" timestamp with time zone DEFAULT now() NOT NULL,
	"filled_at" timestamp with time zone,
	CONSTRAINT "slot_gaps_stream_from_slot_pk" PRIMARY KEY("stream","from_slot")
);
--> statement-breakpoint
CREATE TABLE "tokens" (
	"mint" text PRIMARY KEY NOT NULL,
	"symbol" text NOT NULL,
	"name" text NOT NULL,
	"decimals" smallint NOT NULL,
	"token_program" text NOT NULL,
	"extensions" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"extensions_ok" boolean DEFAULT false NOT NULL,
	"freeze_authority" text,
	"logo_url" text,
	"usd_price" text,
	"usd_price_at" timestamp with time zone,
	"first_seen_slot" bigint NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "tokens_decimals" CHECK ("tokens"."decimals" BETWEEN 0 AND 18)
);
--> statement-breakpoint
CREATE TABLE "trades" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "trades_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"chain_id" smallint DEFAULT 1 NOT NULL,
	"asset" text NOT NULL,
	"collection_id" text NOT NULL,
	"buyer" text NOT NULL,
	"seller" text NOT NULL,
	"price_lamports" bigint NOT NULL,
	"fee_lamports" bigint NOT NULL,
	"royalty_lamports" bigint DEFAULT 0 NOT NULL,
	"venue" text DEFAULT 'phewrun' NOT NULL,
	"slot" bigint NOT NULL,
	"block_ts" bigint NOT NULL,
	"signature" text NOT NULL,
	CONSTRAINT "trades_signature_unique" UNIQUE("signature")
);
--> statement-breakpoint
CREATE TABLE "traits" (
	"id" text PRIMARY KEY NOT NULL,
	"collection_id" text NOT NULL,
	"category" text NOT NULL,
	"name" text NOT NULL,
	"layer" smallint NOT NULL,
	"weight" integer NOT NULL,
	"asset_uri" text,
	"sha256" text,
	"rules" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"mint_count" integer DEFAULT 0 NOT NULL,
	CONSTRAINT "traits_weight" CHECK ("traits"."weight" > 0)
);
--> statement-breakpoint
CREATE TABLE "wallets" (
	"address" text PRIMARY KEY NOT NULL,
	"prefs" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"handle" text,
	"display_name" text,
	"bio" text,
	"avatar_asset" text,
	"banner_asset" text,
	"links" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"is_public" boolean DEFAULT false NOT NULL,
	"verified_at" timestamp with time zone,
	"first_seen_at" timestamp with time zone DEFAULT now() NOT NULL,
	"last_seen_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "wallets_handle_unique" UNIQUE("handle"),
	CONSTRAINT "wallets_bio_len" CHECK ("wallets"."bio" IS NULL OR length("wallets"."bio") <= 280)
);
--> statement-breakpoint
CREATE TABLE "achievements" (
	"id" text PRIMARY KEY NOT NULL,
	"name" text NOT NULL,
	"description" text NOT NULL,
	"icon" text NOT NULL,
	"criteria" jsonb NOT NULL,
	"xp_reward" integer DEFAULT 0 NOT NULL,
	"secret" boolean DEFAULT false NOT NULL,
	"active" boolean DEFAULT true NOT NULL
);
--> statement-breakpoint
CREATE TABLE "follows" (
	"follower" text NOT NULL,
	"followee" text NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "follows_follower_followee_pk" PRIMARY KEY("follower","followee"),
	CONSTRAINT "no_self_follow" CHECK ("follows"."follower" <> "follows"."followee")
);
--> statement-breakpoint
CREATE TABLE "leaderboard_snapshots" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "leaderboard_snapshots_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"board" text NOT NULL,
	"period" text NOT NULL,
	"captured_at" timestamp with time zone DEFAULT now() NOT NULL,
	"entries" jsonb NOT NULL
);
--> statement-breakpoint
CREATE TABLE "wallet_achievements" (
	"wallet" text NOT NULL,
	"achievement_id" text NOT NULL,
	"earned_at" timestamp with time zone DEFAULT now() NOT NULL,
	"signature" text,
	CONSTRAINT "wallet_achievements_wallet_achievement_id_pk" PRIMARY KEY("wallet","achievement_id")
);
--> statement-breakpoint
CREATE TABLE "wallet_stats" (
	"wallet" text PRIMARY KEY NOT NULL,
	"xp_total" bigint DEFAULT 0 NOT NULL,
	"level" smallint DEFAULT 1 NOT NULL,
	"lifetime_par_locked" numeric(39, 0) DEFAULT 0 NOT NULL,
	"lifetime_volume_lamports" bigint DEFAULT 0 NOT NULL,
	"positions_created" integer DEFAULT 0 NOT NULL,
	"positions_redeemed" integer DEFAULT 0 NOT NULL,
	"coupons_claimed" integer DEFAULT 0 NOT NULL,
	"best_rarity" "rarity_band",
	"mythics_pulled" integer DEFAULT 0 NOT NULL,
	"streak_weeks" integer DEFAULT 0 NOT NULL,
	"longest_streak_weeks" integer DEFAULT 0 NOT NULL,
	"last_active_week" integer,
	"awards_7d" integer DEFAULT 0 NOT NULL,
	"awards_7d_reset_at" timestamp with time zone,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "xp_events" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "xp_events_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"wallet" text NOT NULL,
	"kind" text NOT NULL,
	"base_xp" integer NOT NULL,
	"multiplier_bps" integer DEFAULT 10000 NOT NULL,
	"awarded_xp" integer NOT NULL,
	"position_pda" text,
	"asset" text,
	"signature" text,
	"slot" bigint,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "xp_base_nonneg" CHECK ("xp_events"."base_xp" >= 0),
	CONSTRAINT "xp_awarded_nonneg" CHECK ("xp_events"."awarded_xp" >= 0)
);
--> statement-breakpoint
ALTER TABLE "collection_stats" ADD CONSTRAINT "collection_stats_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "collections" ADD CONSTRAINT "collections_chain_id_chains_id_fk" FOREIGN KEY ("chain_id") REFERENCES "public"."chains"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "generation_commitments" ADD CONSTRAINT "generation_commitments_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "grid_items" ADD CONSTRAINT "grid_items_asset_nfts_asset_fk" FOREIGN KEY ("asset") REFERENCES "public"."nfts"("asset") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "listings" ADD CONSTRAINT "listings_asset_nfts_asset_fk" FOREIGN KEY ("asset") REFERENCES "public"."nfts"("asset") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "nfts" ADD CONSTRAINT "nfts_asset_positions_asset_fk" FOREIGN KEY ("asset") REFERENCES "public"."positions"("asset") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "nfts" ADD CONSTRAINT "nfts_chain_id_chains_id_fk" FOREIGN KEY ("chain_id") REFERENCES "public"."chains"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "nfts" ADD CONSTRAINT "nfts_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "nfts" ADD CONSTRAINT "nfts_commitment_id_generation_commitments_id_fk" FOREIGN KEY ("commitment_id") REFERENCES "public"."generation_commitments"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "positions" ADD CONSTRAINT "positions_chain_id_chains_id_fk" FOREIGN KEY ("chain_id") REFERENCES "public"."chains"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "positions" ADD CONSTRAINT "positions_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "positions" ADD CONSTRAINT "positions_token_mint_tokens_mint_fk" FOREIGN KEY ("token_mint") REFERENCES "public"."tokens"("mint") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "trades" ADD CONSTRAINT "trades_asset_nfts_asset_fk" FOREIGN KEY ("asset") REFERENCES "public"."nfts"("asset") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "trades" ADD CONSTRAINT "trades_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "traits" ADD CONSTRAINT "traits_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "follows" ADD CONSTRAINT "follows_follower_wallets_address_fk" FOREIGN KEY ("follower") REFERENCES "public"."wallets"("address") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "follows" ADD CONSTRAINT "follows_followee_wallets_address_fk" FOREIGN KEY ("followee") REFERENCES "public"."wallets"("address") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "wallet_achievements" ADD CONSTRAINT "wallet_achievements_wallet_wallets_address_fk" FOREIGN KEY ("wallet") REFERENCES "public"."wallets"("address") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "wallet_achievements" ADD CONSTRAINT "wallet_achievements_achievement_id_achievements_id_fk" FOREIGN KEY ("achievement_id") REFERENCES "public"."achievements"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "wallet_stats" ADD CONSTRAINT "wallet_stats_wallet_wallets_address_fk" FOREIGN KEY ("wallet") REFERENCES "public"."wallets"("address") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "xp_events" ADD CONSTRAINT "xp_events_wallet_wallets_address_fk" FOREIGN KEY ("wallet") REFERENCES "public"."wallets"("address") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "xp_events" ADD CONSTRAINT "xp_events_position_pda_positions_position_pda_fk" FOREIGN KEY ("position_pda") REFERENCES "public"."positions"("position_pda") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "collections_mint_active" ON "collections" USING btree ("token_mint") WHERE "collections"."active";--> statement-breakpoint
CREATE UNIQUE INDEX "gc_coll_version" ON "generation_commitments" USING btree ("collection_id","version");--> statement-breakpoint
CREATE INDEX "gi_below_par" ON "grid_items" USING btree ("collection_id","deviation_bps","asset") WHERE "grid_items"."price_lamports" IS NOT NULL AND "grid_items"."deviation_bps" < 0;--> statement-breakpoint
CREATE INDEX "gi_redeemable" ON "grid_items" USING btree ("unlock_ts","price_lamports","asset") WHERE "grid_items"."stored_status" = 'ACTIVE';--> statement-breakpoint
CREATE INDEX "gi_rank" ON "grid_items" USING btree ("collection_id","rank","asset") WHERE "grid_items"."rank" IS NOT NULL;--> statement-breakpoint
CREATE INDEX "gi_owner" ON "grid_items" USING btree ("owner","unlock_ts");--> statement-breakpoint
CREATE INDEX "gi_band" ON "grid_items" USING btree ("collection_id","rarity_band","price_lamports","asset");--> statement-breakpoint
CREATE INDEX "gi_coupon" ON "grid_items" USING btree ("collection_id","price_lamports") WHERE "grid_items"."product" = 'LP_CLMM';--> statement-breakpoint
CREATE UNIQUE INDEX "listings_one_open" ON "listings" USING btree ("asset") WHERE "listings"."status" = 'OPEN';--> statement-breakpoint
CREATE INDEX "listings_seller" ON "listings" USING btree ("seller","status");--> statement-breakpoint
CREATE INDEX "nfts_owner" ON "nfts" USING btree ("owner") WHERE NOT "nfts"."burned";--> statement-breakpoint
CREATE INDEX "nfts_coll_rank" ON "nfts" USING btree ("collection_id","rank");--> statement-breakpoint
CREATE INDEX "nfts_pending" ON "nfts" USING btree ("collection_id","seq") WHERE "nfts"."reveal_status" = 'PENDING_REVEAL';--> statement-breakpoint
CREATE UNIQUE INDEX "nfts_coll_seq" ON "nfts" USING btree ("collection_id","seq") WHERE "nfts"."seq" IS NOT NULL;--> statement-breakpoint
CREATE INDEX "pos_owner_lookup" ON "positions" USING btree ("collection_id","stored_status","unlock_ts");--> statement-breakpoint
CREATE INDEX "pos_unlocking_soon" ON "positions" USING btree ("unlock_ts") WHERE "positions"."stored_status" = 'ACTIVE';--> statement-breakpoint
CREATE INDEX "pos_token" ON "positions" USING btree ("token_mint","stored_status");--> statement-breakpoint
CREATE INDEX "pos_updated_slot" ON "positions" USING btree ("updated_slot");--> statement-breakpoint
CREATE INDEX "tokens_allowed" ON "tokens" USING btree ("extensions_ok") WHERE "tokens"."extensions_ok";--> statement-breakpoint
CREATE INDEX "trades_coll_time" ON "trades" USING btree ("collection_id","block_ts");--> statement-breakpoint
CREATE INDEX "trades_asset" ON "trades" USING btree ("asset","block_ts");--> statement-breakpoint
CREATE UNIQUE INDEX "traits_unique" ON "traits" USING btree ("collection_id","category","name");--> statement-breakpoint
CREATE INDEX "traits_coll_cat" ON "traits" USING btree ("collection_id","category");--> statement-breakpoint
CREATE UNIQUE INDEX "wallets_handle_ci" ON "wallets" USING btree (lower("handle")) WHERE "wallets"."handle" IS NOT NULL;--> statement-breakpoint
CREATE INDEX "follows_followee" ON "follows" USING btree ("followee");--> statement-breakpoint
CREATE UNIQUE INDEX "lb_unique" ON "leaderboard_snapshots" USING btree ("board","period","captured_at");--> statement-breakpoint
CREATE INDEX "lb_latest" ON "leaderboard_snapshots" USING btree ("board","period","captured_at");--> statement-breakpoint
CREATE INDEX "ws_xp" ON "wallet_stats" USING btree ("xp_total");--> statement-breakpoint
CREATE INDEX "ws_par" ON "wallet_stats" USING btree ("lifetime_par_locked");--> statement-breakpoint
CREATE INDEX "ws_volume" ON "wallet_stats" USING btree ("lifetime_volume_lamports");--> statement-breakpoint
CREATE INDEX "ws_streak" ON "wallet_stats" USING btree ("streak_weeks");--> statement-breakpoint
CREATE UNIQUE INDEX "xp_once_per_source" ON "xp_events" USING btree ("wallet","kind","signature","position_pda");--> statement-breakpoint
CREATE INDEX "xp_wallet_time" ON "xp_events" USING btree ("wallet","created_at");