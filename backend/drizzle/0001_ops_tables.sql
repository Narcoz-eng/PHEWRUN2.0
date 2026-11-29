CREATE TABLE "audit_log" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "audit_log_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"actor" text NOT NULL,
	"action" text NOT NULL,
	"target" text,
	"before" jsonb,
	"after" jsonb,
	"ip" "inet",
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "auth_nonces" (
	"nonce" text PRIMARY KEY NOT NULL,
	"wallet" text NOT NULL,
	"expires_at" timestamp with time zone NOT NULL,
	"used_at" timestamp with time zone
);
--> statement-breakpoint
CREATE TABLE "coupon_claims" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "coupon_claims_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"position_pda" text NOT NULL,
	"claimant" text NOT NULL,
	"mint_a" text NOT NULL,
	"amount_a" numeric(39, 0) NOT NULL,
	"mint_b" text NOT NULL,
	"amount_b" numeric(39, 0) NOT NULL,
	"protocol_cut_a" numeric(39, 0) DEFAULT 0 NOT NULL,
	"protocol_cut_b" numeric(39, 0) DEFAULT 0 NOT NULL,
	"slot" bigint NOT NULL,
	"signature" text NOT NULL,
	CONSTRAINT "coupon_claims_signature_unique" UNIQUE("signature")
);
--> statement-breakpoint
CREATE TABLE "fee_ledger" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "fee_ledger_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"kind" text NOT NULL,
	"payer" text NOT NULL,
	"amount_lamports" bigint,
	"token_mint" text,
	"token_amount" numeric(39, 0),
	"position_pda" text,
	"slot" bigint NOT NULL,
	"signature" text NOT NULL
);
--> statement-breakpoint
CREATE TABLE "notifications" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "notifications_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"wallet" text NOT NULL,
	"kind" text NOT NULL,
	"payload" jsonb NOT NULL,
	"read_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "offers" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "offers_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"asset" text,
	"collection_id" text,
	"bidder" text NOT NULL,
	"price_lamports" bigint NOT NULL,
	"expires_ts" bigint,
	"status" "listing_status" DEFAULT 'OPEN' NOT NULL,
	"created_slot" bigint NOT NULL,
	"created_sig" text NOT NULL,
	CONSTRAINT "offer_price_positive" CHECK ("offers"."price_lamports" > 0),
	CONSTRAINT "offer_target" CHECK (num_nonnulls("offers"."asset", "offers"."collection_id") = 1)
);
--> statement-breakpoint
CREATE TABLE "reconciliation_runs" (
	"id" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "reconciliation_runs_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"started_at" timestamp with time zone DEFAULT now() NOT NULL,
	"finished_at" timestamp with time zone,
	"accounts_read" integer DEFAULT 0 NOT NULL,
	"drift_found" integer DEFAULT 0 NOT NULL,
	"drift_repaired" integer DEFAULT 0 NOT NULL,
	"details" jsonb DEFAULT '[]'::jsonb NOT NULL
);
--> statement-breakpoint
ALTER TABLE "coupon_claims" ADD CONSTRAINT "coupon_claims_position_pda_positions_position_pda_fk" FOREIGN KEY ("position_pda") REFERENCES "public"."positions"("position_pda") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "notifications" ADD CONSTRAINT "notifications_wallet_wallets_address_fk" FOREIGN KEY ("wallet") REFERENCES "public"."wallets"("address") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "offers" ADD CONSTRAINT "offers_asset_nfts_asset_fk" FOREIGN KEY ("asset") REFERENCES "public"."nfts"("asset") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "offers" ADD CONSTRAINT "offers_collection_id_collections_id_fk" FOREIGN KEY ("collection_id") REFERENCES "public"."collections"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "audit_actor_time" ON "audit_log" USING btree ("actor","created_at");--> statement-breakpoint
CREATE INDEX "auth_nonces_gc" ON "auth_nonces" USING btree ("expires_at");--> statement-breakpoint
CREATE INDEX "coupon_position" ON "coupon_claims" USING btree ("position_pda","slot");--> statement-breakpoint
CREATE UNIQUE INDEX "fee_once" ON "fee_ledger" USING btree ("signature","kind","payer");--> statement-breakpoint
CREATE INDEX "fee_kind_slot" ON "fee_ledger" USING btree ("kind","slot");--> statement-breakpoint
CREATE INDEX "notif_unread" ON "notifications" USING btree ("wallet","created_at") WHERE "notifications"."read_at" IS NULL;--> statement-breakpoint
CREATE INDEX "offers_asset" ON "offers" USING btree ("asset","status","price_lamports");--> statement-breakpoint
CREATE INDEX "offers_coll" ON "offers" USING btree ("collection_id","status","price_lamports") WHERE "offers"."collection_id" IS NOT NULL;