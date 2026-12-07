'use strict';

const { test } = require('node:test');
const { runPackagedSmoke } = require('../scripts/smoke-packaged');

const packagedApp = process.env.SYNEVID_PACKAGED_APP;

test('installed Electron artifact connects, analyzes, verifies its receipt, and shuts down', {
  skip: packagedApp ? false : 'Set SYNEVID_PACKAGED_APP to run this native packaged-app integration test',
}, async () => {
  await runPackagedSmoke(packagedApp);
});
