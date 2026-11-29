import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {
  checkDbResilienceContract,
  findBypasses,
  productionSource,
} from './check_db_resilience_contract.mjs';

test('test-module fault injection may hold sockets directly', () => {
  const source = `\
pub async fn handler() {}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn inject_pool_exhaustion() {
        let connection = state.pool.get().await.unwrap();
        let _ = tokio::time::timeout(state.request_timeout, async {}).await;
    }
}
`;
  assert(!productionSource(source).includes('pool.get'));
  assert.deepEqual(findBypasses(source, 'native/roll-service/src/example.rs'), []);
});

test('direct pool acquisition and fresh per-phase timeouts are rejected', () => {
  const source = `\
pub async fn handler(state: &AppState) -> Result<(), ApiError> {
    let connection = state.pool.get().await.map_err(|_| ApiError::database_unavailable())?;
    let _ = tokio::time::timeout(state.request_timeout, async {}).await;
    Ok(())
}
`;
  const findings = findBypasses(source, 'native/roll-service/src/example.rs');
  assert.equal(findings.length, 2);
  assert.match(findings[0], /direct pool acquisition/);
  assert.match(findings[1], /resets the request budget/);
});

test('the canonical db module is allowed to acquire connections', () => {
  const source = `\
pub async fn acquire(state: &AppState) -> Result<Object, ApiError> {
    tokio::time::timeout(db_budget(state), state.pool.get()).await
}
`;
  assert.deepEqual(findBypasses(source, 'native/roll-service/src/db.rs'), []);
});

test('contract invariants fail closed when the shared deadline is removed', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'db-resilience-guard-'));
  t.after(() => fs.rmSync(root, {recursive: true, force: true}));
  const src = path.join(root, 'native', 'roll-service', 'src');
  fs.mkdirSync(src, {recursive: true});
  fs.writeFileSync(path.join(src, 'lib.rs'), 'async fn bound_request() {}\n');
  fs.writeFileSync(
    path.join(src, 'db.rs'),
    'pub async fn checkout() {}\npub async fn acquire() {}\n' +
      'pub async fn probe() {}\npub(crate) async fn query_one_optional() {}\n',
  );
  const findings = checkDbResilienceContract(root);
  assert(findings.some(finding => finding.includes('REQUEST_DEADLINE')));
  assert.equal(
    findings.filter(finding => finding.includes('must draw from db_budget')).length,
    4,
  );
});

test('the live repository satisfies the database resilience contract', () => {
  assert.deepEqual(checkDbResilienceContract(), []);
});
