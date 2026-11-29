import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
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

test('the route-family inventory covers every live census route deterministically', async () => {
  const {buildInventory, familyFor, INVENTORY_PATH} = await import(
    './generate_db_resilience_inventory.mjs'
  );
  const inventory = JSON.parse(fs.readFileSync(path.join(repoRoot, INVENTORY_PATH), 'utf8'));
  assert.deepEqual(inventory, buildInventory(repoRoot));
  assert.equal(inventory.summary.covered_routes, inventory.summary.live_routes);
  assert.ok(inventory.route_families.length >= 10);
  for (const family of inventory.route_families) {
    assert.deepEqual(family.guarantees, inventory.canonical_guarantees);
  }
  assert.equal(familyFor('auth::handlers::login').family, 'auth-and-credentials');
  assert.equal(familyFor('issue_handler::read_rate_issue').family, 'issues-and-ratings');
  assert.equal(familyFor('roll_offer::offer').family, 'roll-and-option-e');
});

test('the guard rejects a missing or stale route-family inventory', async () => {
  const {INVENTORY_PATH} = await import('./generate_db_resilience_inventory.mjs');
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'db-resilience-inventory-'));
  try {
    const src = path.join(root, 'native', 'roll-service', 'src');
    fs.mkdirSync(src, {recursive: true});
    fs.writeFileSync(path.join(src, 'lib.rs'), 'async fn bound_request() { REQUEST_DEADLINE.scope(x); }\n');
    fs.writeFileSync(
      path.join(src, 'db.rs'),
      [
        'enum DbFailureClass { Wait, Create, Recycle, Connect, Probe, Permanent, Deadline }',
        'fn retryable(&self) -> bool {}',
        'async fn checkout() { db_budget(state); }',
        'async fn acquire() { db_budget(state); }',
        'async fn probe() { db_budget(state); }',
        'async fn query_one_optional() { db_budget(state); }',
        'async fn recover() { match acquire(state, attempt_timeout).await {} }',
        'const CHECKOUT_ATTEMPTS = 3; let _ = rand::random::<u64>();',
        'let _ = is_transport_failure(&error); let _ = Object::take(connection);',
        'let _ = TimeoutType::Wait; let _ = TimeoutType::Create; let _ = TimeoutType::Recycle;',
        'let _ = PoolError::Closed; let _ = PoolError::NoRuntimeSpecified;',
        'tracing::warn!(stage, class, attempt, elapsed_ms, remaining_ms);',
      ].join('\n'),
    );
    let findings = checkDbResilienceContract(root);
    assert(findings.some(f => f.includes(INVENTORY_PATH)));
    const docs = path.join(root, 'docs', 'api');
    fs.mkdirSync(docs, {recursive: true});
    fs.copyFileSync(path.join(repoRoot, 'docs/api/live-route-census.json'), path.join(docs, 'live-route-census.json'));
    fs.writeFileSync(path.join(root, INVENTORY_PATH), '{}\n');
    findings = checkDbResilienceContract(root);
    assert(findings.some(f => f.includes('missing or invalid') || f.includes('stale')));
  } finally {
    fs.rmSync(root, {recursive: true, force: true});
  }
});

test('the guard rejects an early acquisition exit in recover() (A6)', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'db-resilience-a6-'));
  t.after(() => fs.rmSync(root, {recursive: true, force: true}));
  const src = path.join(root, 'native', 'roll-service', 'src');
  fs.mkdirSync(src, {recursive: true});
  for (const file of ['lib.rs', 'db.rs']) {
    fs.copyFileSync(
      path.join(repoRoot, 'native', 'roll-service', 'src', file),
      path.join(src, file),
    );
  }
  for (const file of [
    'docs/api/live-route-census.json',
    'docs/api/db-resilience-inventory.json',
  ]) {
    const target = path.join(root, file);
    fs.mkdirSync(path.dirname(target), {recursive: true});
    fs.copyFileSync(path.join(repoRoot, file), target);
  }
  const dbFile = path.join(src, 'db.rs');
  const original = fs.readFileSync(dbFile, 'utf8');
  assert(original.includes('match acquire(state, attempt_timeout).await'));
  fs.writeFileSync(
    dbFile,
    original.replace(
      'match acquire(state, attempt_timeout).await {',
      'let _connection = acquire(state, attempt_timeout).await?; if false {',
    ),
  );
  const findings = checkDbResilienceContract(root);
  assert(findings.some(f => f.includes('exits on a transient acquisition error')));
});

test('findBypasses catches direct connect/builder bypass patterns and honors documented files', () => {
  const findings = findBypasses(
    [
      'pub async fn h() {',
      '  let _ = tokio_postgres::connect("x", tokio_postgres::NoTls).await;',
      '  let _ = state.pool.try_get().await;',
      '  let _ = state.pool.get_owned().await;',
      '  let _ = deadpool_postgres::Pool::builder(mgr).build().unwrap();',
      '}',
    ].join('\n'),
    'native/roll-service/src/example.rs',
  );
  assert(findings.some(f => f.includes('tokio_postgres::connect')));
  assert(findings.some(f => f.includes('pool.try_get')));
  assert(findings.some(f => f.includes('pool.get_owned')));
  assert(findings.some(f => f.includes('Pool::builder')));
  assert.deepEqual(
    findBypasses(
      'pub fn build() { let _ = deadpool_postgres::Pool::builder(mgr).build(); }\n',
      'native/roll-service/src/lib.rs',
    ),
    [],
  );
});
