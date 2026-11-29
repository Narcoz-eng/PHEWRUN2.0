import { defineConfig } from 'drizzle-kit';

export default defineConfig({
  schema: './src/db/schema/index.ts',
  out: './drizzle',
  dialect: 'postgresql',
  dbCredentials: {
    url: process.env.DATABASE_URL ?? 'postgres://phewrun:phewrun@localhost:5432/phewrun',
  },
  // Generated SQL is reviewed and committed. We never auto-apply to anything
  // but a local database — production migrations go through CI with a plan.
  strict: true,
  verbose: true,
});
