const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const test = require('node:test');

function createHarness() {
  const userProperties = new Map();
  const fetchCalls = [];
  let responseStatus = 200;
  let responseBody = '[]';
  const configState = { controls: [], dateRangeRequired: false };

  function fieldBuilder() {
    const field = {};
    field.setId = function(value) { field.id = value; return field; };
    field.setName = function(value) { field.name = value; return field; };
    field.setType = function(value) { field.type = value; return field; };
    field.setAggregation = function(value) { field.aggregation = value; return field; };
    field.getId = function() { return field.id; };
    return field;
  }

  function fieldsBuilder(initial) {
    const list = initial || [];
    return {
      newDimension() { const field = fieldBuilder(); field.kind = 'dimension'; list.push(field); return field; },
      newMetric() { const field = fieldBuilder(); field.kind = 'metric'; list.push(field); return field; },
      forIds(ids) { return fieldsBuilder(list.filter(field => ids.includes(field.id))); },
      asArray() { return list; },
      build() { return list.map(field => ({ ...field })); }
    };
  }

  const cc = {
    AuthType: { KEY: 'KEY' },
    FieldType: {
      NUMBER: 'NUMBER',
      TEXT: 'TEXT',
      PERCENT: 'PERCENT',
      YEAR_MONTH_DAY: 'YEAR_MONTH_DAY'
    },
    AggregationType: { SUM: 'SUM', AVG: 'AVG' },
    newAuthTypeResponse() {
      const result = {};
      return {
        setAuthType(type) { result.type = type; return this; },
        build() { return result; }
      };
    },
    getConfig() {
      return {
        newInfo() {
          const item = {};
          return {
            setId(value) { item.id = value; return this; },
            setText(value) { item.text = value; configState.controls.push(item); return this; }
          };
        },
        newTextInput() {
          const item = { type: 'text' };
          return {
            setId(value) { item.id = value; return this; },
            setName(value) { item.name = value; return this; },
            setHelpText(value) { item.helpText = value; return this; },
            setPlaceholder(value) { item.placeholder = value; return this; },
            build() { configState.controls.push(item); return this; }
          };
        },
        newSelectSingle() {
          const item = { type: 'select', options: [] };
          const builder = {
            setId(value) { item.id = value; return builder; },
            setName(value) { item.name = value; return builder; },
            addOption(option) { item.options.push(option); return builder; }
          };
          configState.controls.push(item);
          return builder;
        },
        newOptionBuilder() {
          const option = {};
          const builder = {
            setLabel(value) { option.label = value; builder.label = value; return builder; },
            setValue(value) { option.value = value; builder.value = value; return builder; }
          };
          return builder;
        },
        setDateRangeRequired(value) { configState.dateRangeRequired = value; },
        build() { return configState; }
      };
    },
    getFields() { return fieldsBuilder(); },
    newUserError() {
      const error = {};
      const builder = {
        setText(value) { error.text = value; return builder; },
        setDebugText(value) { error.debugText = value; return builder; },
        throwException() { throw new Error(error.text + ' ' + error.debugText); }
      };
      return builder;
    }
  };

  const context = {
    DataStudioApp: { createCommunityConnector: () => cc },
    PropertiesService: {
      getUserProperties() {
        return {
          getProperty: key => userProperties.get(key) || null,
          setProperty: (key, value) => userProperties.set(key, value),
          deleteProperty: key => userProperties.delete(key)
        };
      }
    },
    UrlFetchApp: {
      fetch(url, options) {
        fetchCalls.push({ url, options });
        return {
          getResponseCode: () => responseStatus,
          getContentText: () => responseBody
        };
      }
    }
  };

  const source = fs.readFileSync(
    path.join(__dirname, 'Code.js'),
    'utf8'
  );
  vm.runInNewContext(source, context, { filename: 'Code.js' });

  return {
    context,
    userProperties,
    fetchCalls,
    configState,
    setResponse(status, body) {
      responseStatus = status;
      responseBody = typeof body === 'string' ? body : JSON.stringify(body);
    }
  };
}

test('uses Looker Studio KEY authentication and stores credentials per user', () => {
  const h = createHarness();
  assert.equal(h.context.getAuthType().type, 'KEY');
  assert.equal(h.context.isAuthValid(), false);
  assert.equal(h.context.setCredentials({ key: 'aster_read_key' }).errorCode, 'NONE');
  assert.equal(h.context.isAuthValid(), true);
  assert.equal(h.userProperties.get('aster.projectReadKey'), 'aster_read_key');
  h.context.resetAuth();
  assert.equal(h.context.isAuthValid(), false);
});

test('requires a date range and exposes the supported report choices', () => {
  const h = createHarness();
  const config = h.context.getConfig();
  assert.equal(config.dateRangeRequired, true);
  const reportControl = config.controls.find(control => control.id === 'reportType');
  assert.ok(reportControl);
  assert.deepEqual(reportControl.options.map(option => option.value), [
    'overview', 'timeseries', 'pages', 'referrers', 'campaigns', 'countries', 'devices', 'goals'
  ]);
});

test('builds a report-specific schema', () => {
  const h = createHarness();
  const schema = h.context.getSchema({ configParams: { reportType: 'pages' } }).schema;
  assert.ok(schema.some(field => field.id === 'pathname'));
  assert.ok(schema.some(field => field.id === 'share' && field.type === 'PERCENT'));
});

test('fetches timeseries with a bearer key and formats Looker Studio dates', () => {
  const h = createHarness();
  h.context.setCredentials({ key: 'aster_read_key' });
  h.setResponse(200, [
    { date: '2026-12-01', pageviews: 10, visitors: 4 },
    { date: '2026-12-02', pageviews: 12, visitors: 5 }
  ]);

  const result = h.context.getData({
    configParams: {
      apiBaseUrl: 'https://analytics.example.com/',
      reportType: 'timeseries',
      timezone: 'Europe/Paris'
    },
    dateRange: { startDate: '2026-12-01', endDate: '2026-12-02' },
    fields: [{ name: 'date' }, { name: 'pageviews' }]
  });

  assert.deepEqual(JSON.parse(JSON.stringify(result.rows)), [
    { values: ['20261201', 10] },
    { values: ['20261202', 12] }
  ]);
  assert.match(h.fetchCalls[0].url, /^https:\/\/analytics\.example\.com\/api\/v1\/analytics\/timeseries\?/);
  assert.match(h.fetchCalls[0].url, /from=2026-12-01/);
  assert.equal(h.fetchCalls[0].options.headers.Authorization, 'Bearer aster_read_key');
  assert.equal(h.fetchCalls[0].options.followRedirects, false);
});

test('converts Aster percentage values to Looker Studio fractions', () => {
  const h = createHarness();
  h.context.setCredentials({ key: 'aster_read_key' });
  h.setResponse(200, [
    { value: '/home', pageviews: 50, visitors: 20, visits: 25, share: 25 }
  ]);
  const result = h.context.getData({
    configParams: {
      apiBaseUrl: 'https://analytics.example.com',
      reportType: 'pages',
      timezone: 'UTC'
    },
    dateRange: { startDate: '2026-12-01', endDate: '2026-12-02' },
    fields: [{ name: 'pathname' }, { name: 'share' }]
  });
  assert.deepEqual(JSON.parse(JSON.stringify(result.rows)), [
    { values: ['/home', 0.25] }
  ]);
});

test('preserves Aster bounce rate fractions for Looker Studio', () => {
  const h = createHarness();
  h.context.setCredentials({ key: 'aster_read_key' });
  h.setResponse(200, {
    pageviews: 100,
    visitors: 50,
    sessions: 60,
    events: 120,
    views_per_visit: 1.67,
    bounce_rate: 0.42,
    visit_duration: 45
  });
  const result = h.context.getData({
    configParams: {
      apiBaseUrl: 'https://analytics.example.com',
      reportType: 'overview',
      timezone: 'UTC'
    },
    dateRange: { startDate: '2026-12-01', endDate: '2026-12-02' },
    fields: [{ name: 'bounce_rate' }, { name: 'pageviews' }]
  });
  assert.deepEqual(JSON.parse(JSON.stringify(result.rows)), [
    { values: [0.42, 100] }
  ]);
});

test('rejects insecure or credential-bearing API base URLs', () => {
  const h = createHarness();
  for (const url of [
    'http://analytics.example.com',
    'https://user:pass@analytics.example.com',
    'https://analytics.example.com?token=secret',
    'https://analytics.example.com/#fragment'
  ]) {
    assert.throws(() => h.context.normalizeApiBaseUrl(url), /HTTPS/);
  }
});

test('surfaces API authorization and upstream failures without following redirects', () => {
  const h = createHarness();
  h.context.setCredentials({ key: 'aster_read_key' });
  h.setResponse(401, { error: 'invalid API key' });
  assert.throws(() => h.context.getData({
    configParams: {
      apiBaseUrl: 'https://analytics.example.com',
      reportType: 'overview',
      timezone: 'UTC'
    },
    dateRange: { startDate: '2026-12-01', endDate: '2026-12-02' },
    fields: [{ name: 'pageviews' }]
  }), /Aster API returned HTTP 401/);
});
