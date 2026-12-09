// Phase 9: Electron SOAP Protocol Tests
// Tests SOAP integration within Electron app

import { test, describe } from 'node:test';
import assert from 'node:assert';
import { spawn } from 'child_process';
import path from 'path';

const ELECTRON_PATH = process.env.ELECTRON_PATH || 'electron';
const APP_PATH = path.join(process.cwd(), 'dist');

let electronProcess = null;

async function launchApp() {
  return new Promise((resolve, reject) => {
    const proc = spawn(ELECTRON_PATH, [APP_PATH, '--test-mode'], {
      env: { ...process.env, SYNEVID_TEST_MODE: '1' },
      stdio: ['ignore', 'pipe', 'pipe'],
    });

    proc.on('error', reject);
    setTimeout(() => resolve(proc), 3000);
  });
}

function killApp(proc) {
  if (proc) proc.kill();
}

describe('Electron SOAP Tests', () => {
  test('launches Electron app in test mode', async () => {
    electronProcess = await launchApp();
    assert.ok(electronProcess.pid > 0, 'Electron process should have a valid PID');
    killApp(electronProcess);
    electronProcess = null;
  });

  test('SOAP endpoint responds to health check', async () => {
    electronProcess = await launchApp();
    
    // Wait a bit more for SOAP server to start
    await new Promise(resolve => setTimeout(resolve, 2000));
    
    // Test SOAP health endpoint
    const response = await fetch('http://127.0.0.1:3001/health');
    assert.equal(response.status, 200, 'SOAP health endpoint should return 200');
    
    const data = await response.json();
    assert.equal(data.status, 'healthy', 'SOAP health should report healthy');
    
    killApp(electronProcess);
    electronProcess = null;
  });

  test('SOAP endpoint handles GetDeviceInfo request', async () => {
    electronProcess = await launchApp();
    
    await new Promise(resolve => setTimeout(resolve, 2000));
    
    const soapEnvelope = `<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <GetDeviceInfo xmlns="http://synevid.io/soap/device">
      <DeviceId>test-device-001</DeviceId>
    </GetDeviceInfo>
  </soap:Body>
</soap:Envelope>`;

    const response = await fetch('http://127.0.0.1:3001/soap/device', {
      method: 'POST',
      headers: {
        'Content-Type': 'text/xml; charset=utf-8',
        'SOAPAction': 'GetDeviceInfo',
      },
      body: soapEnvelope,
    });
    
    assert.equal(response.status, 200, 'SOAP GetDeviceInfo should return 200');
    
    const responseText = await response.text();
    assert.ok(responseText.includes('GetDeviceInfoResponse'), 'Response should contain GetDeviceInfoResponse');
    
    killApp(electronProcess);
    electronProcess = null;
  });

  test('SOAP endpoint handles SetConfiguration request', async () => {
    electronProcess = await launchApp();
    
    await new Promise(resolve => setTimeout(resolve, 2000));
    
    const soapEnvelope = `<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <SetConfiguration xmlns="http://synevid.io/soap/device">
      <Config>
        <Key>test.key</Key>
        <Value>test-value</Value>
      </Config>
    </SetConfiguration>
  </soap:Body>
</soap:Envelope>`;

    const response = await fetch('http://127.0.0.1:3001/soap/device', {
      method: 'POST',
      headers: {
        'Content-Type': 'text/xml; charset=utf-8',
        'SOAPAction': 'SetConfiguration',
      },
      body: soapEnvelope,
    });
    
    assert.equal(response.status, 200, 'SOAP SetConfiguration should return 200');
    
    const responseText = await response.text();
    assert.ok(responseText.includes('SetConfigurationResponse'), 'Response should contain SetConfigurationResponse');
    
    killApp(electronProcess);
    electronProcess = null;
  });

  test('SOAP endpoint returns fault for invalid request', async () => {
    electronProcess = await launchApp();
    
    await new Promise(resolve => setTimeout(resolve, 2000));
    
    const invalidSoap = `<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <InvalidMethod xmlns="http://synevid.io/soap/device">
    </InvalidMethod>
  </soap:Body>
</soap:Envelope>`;

    const response = await fetch('http://127.0.0.1:3001/soap/device', {
      method: 'POST',
      headers: {
        'Content-Type': 'text/xml; charset=utf-8',
        'SOAPAction': 'InvalidMethod',
      },
      body: invalidSoap,
    });
    
    assert.equal(response.status, 500, 'SOAP should return 500 for invalid method');
    
    const responseText = await response.text();
    assert.ok(responseText.includes('soap:Fault'), 'Response should contain SOAP fault');
    
    killApp(electronProcess);
    electronProcess = null;
  });
});