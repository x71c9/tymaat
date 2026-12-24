`node-24.xml` is the report written by Node.js v24.22.3 for `sample.test.mjs`:

    node --test --test-reporter=junit --test-reporter-destination=test-results/junit.xml

The absolute path of the project is replaced by `/project`. It covers a pass, an
assertion failure, a skip, a todo, a thrown error, a test without a section and
tests inside `describe`.
