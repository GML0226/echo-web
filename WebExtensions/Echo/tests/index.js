/*
 * Node 24 treats a positional `--test` argument as a file/glob, so passing
 * the directory itself (`node --test tests/`) resolves to this index file.
 * Requiring the ESM test files evaluates them and registers every test with
 * the same node:test run. Node 24 supports require() of synchronous ESM.
 */
"use strict";

require("./tracker.test.mjs");
require("./protocol.test.mjs");
require("./ext-api.test.mjs");
require("./background.test.mjs");
