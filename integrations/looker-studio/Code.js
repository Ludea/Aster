var ASTER_CONNECTOR = {
  name: 'Aster',
  version: '1.0.0',
  keyProperty: 'aster.projectReadKey',
  reports: {
    overview: {
      label: 'Overview',
      endpoint: 'summary',
      fields: [
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM'],
        ['sessions', 'Sessions', 'NUMBER', 'SUM'],
        ['events', 'Events', 'NUMBER', 'SUM'],
        ['views_per_visit', 'Views per visit', 'NUMBER', 'AVG'],
        ['bounce_rate', 'Bounce rate', 'PERCENT', 'AVG'],
        ['visit_duration', 'Average visit duration (seconds)', 'NUMBER', 'AVG']
      ]
    },
    timeseries: {
      label: 'Time series',
      endpoint: 'timeseries',
      fields: [
        ['date', 'Date', 'YEAR_MONTH_DAY'],
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM']
      ]
    },
    pages: {
      label: 'Top pages',
      endpoint: 'top-pages',
      fields: [
        ['pathname', 'Page path', 'TEXT'],
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM'],
        ['visits', 'Visits', 'NUMBER', 'SUM'],
        ['share', 'Pageview share', 'PERCENT', 'AVG']
      ]
    },
    referrers: {
      label: 'Top referrers',
      endpoint: 'top-referrers',
      fields: [
        ['referrer', 'Referrer', 'TEXT'],
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM'],
        ['visits', 'Visits', 'NUMBER', 'SUM'],
        ['share', 'Pageview share', 'PERCENT', 'AVG']
      ]
    },
    campaigns: {
      label: 'Campaigns',
      endpoint: 'campaigns',
      fields: [
        ['source', 'UTM source', 'TEXT'],
        ['medium', 'UTM medium', 'TEXT'],
        ['campaign', 'UTM campaign', 'TEXT'],
        ['content', 'UTM content', 'TEXT'],
        ['term', 'UTM term', 'TEXT'],
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM'],
        ['visits', 'Visits', 'NUMBER', 'SUM'],
        ['events', 'Events', 'NUMBER', 'SUM']
      ]
    },
    countries: {
      label: 'Countries',
      endpoint: 'countries',
      fields: [
        ['country', 'Country', 'TEXT'],
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM'],
        ['visits', 'Visits', 'NUMBER', 'SUM']
      ]
    },
    devices: {
      label: 'Devices',
      endpoint: 'devices',
      fields: [
        ['device', 'Device type', 'TEXT'],
        ['pageviews', 'Pageviews', 'NUMBER', 'SUM'],
        ['visitors', 'Unique visitors', 'NUMBER', 'SUM'],
        ['visits', 'Visits', 'NUMBER', 'SUM']
      ]
    },
    goals: {
      label: 'Goals',
      endpoint: 'goals',
      fields: [
        ['goal', 'Goal', 'TEXT'],
        ['goal_type', 'Goal type', 'TEXT'],
        ['events', 'Conversions', 'NUMBER', 'SUM'],
        ['visitors', 'Converting visitors', 'NUMBER', 'SUM'],
        ['revenue_currency', 'Revenue currency', 'TEXT'],
        ['revenue_amount', 'Revenue amount', 'NUMBER', 'SUM']
      ]
    }
  }
};

function getAuthType() {
  var cc = DataStudioApp.createCommunityConnector();
  return cc.newAuthTypeResponse().setAuthType(cc.AuthType.KEY).build();
}

function setCredentials(request) {
  var key = request && request.key ? String(request.key).trim() : '';
  if (!key || key.length > 512 || /[\r\n]/.test(key)) {
    return { errorCode: 'INVALID_CREDENTIALS' };
  }
  PropertiesService.getUserProperties().setProperty(ASTER_CONNECTOR.keyProperty, key);
  return { errorCode: 'NONE' };
}

function isAuthValid() {
  var key = PropertiesService.getUserProperties().getProperty(ASTER_CONNECTOR.keyProperty);
  return Boolean(key && key.length <= 512);
}

function resetAuth() {
  PropertiesService.getUserProperties().deleteProperty(ASTER_CONNECTOR.keyProperty);
}

function getConfig() {
  var cc = DataStudioApp.createCommunityConnector();
  var config = cc.getConfig();

  config.newInfo()
    .setId('instructions')
    .setText('Connect with an Aster project read key. The key is stored as a private connector credential, not as a report configuration field.');

  config.newTextInput()
    .setId('apiBaseUrl')
    .setName('Aster API base URL')
    .setHelpText('HTTPS URL of your Aster instance, without /api/v1. Example: https://analytics.example.com')
    .setPlaceholder('https://analytics.example.com');

  var report = config.newSelectSingle()
    .setId('reportType')
    .setName('Report');
  Object.keys(ASTER_CONNECTOR.reports).forEach(function(id) {
    report.addOption(config.newOptionBuilder()
      .setLabel(ASTER_CONNECTOR.reports[id].label)
      .setValue(id));
  });

  config.newTextInput()
    .setId('timezone')
    .setName('Timezone')
    .setHelpText('IANA timezone used for date boundaries, for example Europe/Paris.')
    .setPlaceholder('UTC');

  config.setDateRangeRequired(true);
  return config.build();
}

function getSchema(request) {
  var report = getReport(request && request.configParams && request.configParams.reportType);
  return { schema: buildFields(report).build() };
}

function getData(request) {
  try {
    var config = validateConfig(request && request.configParams);
    var report = getReport(config.reportType);
    var allFields = buildFields(report);
    var fieldIds = (request.fields || []).map(function(field) {
      return field.name;
    });
    if (!fieldIds.length) {
      throw new Error('Looker Studio did not request any fields.');
    }

    var requestedFields = allFields.forIds(fieldIds);
    var requestedFieldIds = requestedFields.asArray().map(function(field) {
      return field.getId();
    });
    if (requestedFieldIds.length !== fieldIds.length) {
      throw new Error('The request contains a field that is not available in the selected report.');
    }
    var response = fetchReport(config, report, request.dateRange);
    var records = normalizeRecords(config.reportType, response);
    var rows = records.map(function(record) {
      return {
        values: requestedFieldIds.map(function(fieldId) {
          return getFieldValue(config.reportType, record, fieldId);
        })
      };
    });

    return {
      schema: requestedFields.build(),
      rows: rows
    };
  } catch (error) {
    DataStudioApp.createCommunityConnector()
      .newUserError()
      .setText('Aster could not return this report. Check the API URL, project read key and date range.')
      .setDebugText(String(error && error.message ? error.message : error))
      .throwException();
  }
}

function validateConfig(config) {
  if (!config) {
    throw new Error('Connector configuration is missing.');
  }
  var apiBaseUrl = normalizeApiBaseUrl(config.apiBaseUrl);
  var reportType = String(config.reportType || 'overview');
  getReport(reportType);
  var timezone = String(config.timezone || 'UTC').trim();
  if (!/^[A-Za-z0-9_+-]+(?:\/[A-Za-z0-9_+-]+)*$/.test(timezone)) {
    throw new Error('Timezone must be a valid IANA timezone.');
  }
  var key = PropertiesService.getUserProperties().getProperty(ASTER_CONNECTOR.keyProperty);
  if (!key) {
    throw new Error('A project read key has not been configured.');
  }
  return {
    apiBaseUrl: apiBaseUrl,
    reportType: reportType,
    timezone: timezone,
    key: key
  };
}

function normalizeApiBaseUrl(value) {
  var input = String(value || '').trim();
  if (!input) {
    throw new Error('Aster API base URL is required.');
  }
  var match = /^https:\/\/([^/?#]+)(\/[^?#]*)?$/i.exec(input);
  if (!match || match[1].indexOf('@') !== -1 || /[\s\\]/.test(input) ||
      !/^(?:\[[0-9a-f:]+\]|[a-z0-9.-]+)(?::[0-9]{1,5})?$/i.test(match[1])) {
    throw new Error('Aster API base URL must use HTTPS and cannot contain credentials, query parameters or fragments.');
  }
  return input.replace(/\/+$/, '');
}

function getReport(reportType) {
  var report = ASTER_CONNECTOR.reports[reportType];
  if (!report) {
    throw new Error('Unsupported report type: ' + reportType);
  }
  return report;
}

function buildFields(report) {
  var cc = DataStudioApp.createCommunityConnector();
  var fields = cc.getFields();
  report.fields.forEach(function(definition) {
    var id = definition[0];
    var name = definition[1];
    var type = definition[2];
    var aggregation = definition[3];
    var field = aggregation ? fields.newMetric() : fields.newDimension();
    field.setId(id).setName(name).setType(cc.FieldType[type]);
    if (aggregation) {
      field.setAggregation(cc.AggregationType[aggregation]);
    }
  });
  return fields;
}

function fetchReport(config, report, dateRange) {
  if (!dateRange || !dateRange.startDate || !dateRange.endDate) {
    throw new Error('A start and end date are required.');
  }
  var query = [
    'from=' + encodeURIComponent(dateRange.startDate),
    'to=' + encodeURIComponent(dateRange.endDate),
    'timezone=' + encodeURIComponent(config.timezone),
    'limit=50'
  ].join('&');
  var url = config.apiBaseUrl + '/api/v1/analytics/' + report.endpoint + '?' + query;
  var response = UrlFetchApp.fetch(url, {
    method: 'get',
    headers: {
      Authorization: 'Bearer ' + config.key,
      Accept: 'application/json'
    },
    followRedirects: false,
    muteHttpExceptions: true
  });
  var status = response.getResponseCode();
  var body = response.getContentText();
  if (status < 200 || status >= 300) {
    throw new Error('Aster API returned HTTP ' + status + ': ' + body.slice(0, 500));
  }
  return JSON.parse(body);
}

function normalizeRecords(reportType, response) {
  if (reportType === 'overview') {
    return [response];
  }
  if (reportType !== 'goals') {
    return Array.isArray(response) ? response : [];
  }

  var rows = [];
  (Array.isArray(response) ? response : []).forEach(function(goal) {
    var revenues = Array.isArray(goal.revenue) ? goal.revenue : [];
    if (!revenues.length) {
      rows.push({
        goal: goal.name,
        goal_type: goal.goal_type,
        events: goal.events,
        visitors: goal.visitors,
        revenue_currency: '',
        revenue_amount: 0
      });
      return;
    }
    revenues.forEach(function(revenue) {
      rows.push({
        goal: goal.name,
        goal_type: goal.goal_type,
        events: goal.events,
        visitors: goal.visitors,
        revenue_currency: revenue.currency,
        revenue_amount: revenue.amount
      });
    });
  });
  return rows;
}

function getFieldValue(reportType, record, fieldId) {
  var value;
  if (fieldId === 'date') {
    value = String(record.date || '').replace(/-/g, '');
    return value || null;
  }
  if (fieldId === 'pathname') value = record.value;
  else if (fieldId === 'referrer') value = record.value;
  else if (fieldId === 'country') value = record.value;
  else if (fieldId === 'device') value = record.value;
  else if (fieldId === 'goal') value = record.goal || record.name;
  else value = record[fieldId];

  if (fieldId === 'share') {
    return value == null ? 0 : Number(value) / 100;
  }
  if (fieldId === 'bounce_rate') {
    return value == null ? 0 : Number(value);
  }
  if (value == null) {
    return '';
  }
  if (typeof value === 'number') {
    return value;
  }
  var numeric = Number(value);
  return value !== '' && Number.isFinite(numeric) ? numeric : String(value);
}
