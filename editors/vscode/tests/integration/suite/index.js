// The entry VS Code's extension host loads for `--extensionTestsPath`: runs the
// integration tests of PATINA_TEST_SUITE (extension.test.js unless it names another
// file here) with mocha, and rejects if any fails.

'use strict';

const path = require('path');
const Mocha = require('mocha');

exports.run = function run() {
  const mocha = new Mocha({ ui: 'bdd', timeout: 120 * 1000, color: false });
  mocha.addFile(path.join(__dirname, process.env.PATINA_TEST_SUITE || 'extension.test.js'));
  return new Promise((resolve, reject) => {
    mocha.run((failures) => {
      if (failures) {
        reject(new Error(`${failures} integration test(s) failed`));
      } else {
        resolve();
      }
    });
  });
};
