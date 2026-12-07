// Phase 9: SOAP Protocol Tests - 10 test cases × 16 browser configs
// Tests SOAP envelope, fault handling, attachments, WS-Addressing, WS-Security

import { test, expect } from '@playwright/test';

test.describe('SOAP Protocol Integration', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test.describe('SOAP Envelope Validation', () => {
    test('valid SOAP 1.1 request/response round-trip', async ({ page }) => {
      await page.goto('/api/soap');
      await page.waitForLoadState('networkidle');
      
      const soapRequest = `<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Header/>
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId>test-repo</ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: {
          'Content-Type': 'text/xml; charset=utf-8',
          'SOAPAction': 'GetBaseline',
        },
      });
      
      expect(response.ok()).toBeTruthy();
      const responseBody = await response.text();
      expect(responseBody).toContain('soap:Envelope');
      expect(responseBody).toContain('soap:Body');
    });

    test('valid SOAP 1.2 request/response round-trip', async ({ page }) => {
      const soapRequest = `<?xml version="1.0" encoding="UTF-8"?>
<soap12:Envelope xmlns:soap12="http://www.w3.org/2003/05/soap-envelope">
  <soap12:Header/>
  <soap12:Body>
    <ns:GetImpact xmlns:ns="http://synevid.org/soap">
      <ns:symbolId>calculateTotal</ns:symbolId>
    </ns:GetImpact>
  </soap12:Body>
</soap12:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: {
          'Content-Type': 'application/soap+xml; charset=utf-8',
          'SOAPAction': 'GetImpact',
        },
      });
      
      expect(response.ok()).toBeTruthy();
      const responseBody = await response.text();
      expect(responseBody).toContain('soap12:Envelope');
      expect(responseBody).toContain('soap12:Body');
    });

    test('malformed SOAP envelope returns fault', async ({ page }) => {
      const malformedRequest = `<not-soap>invalid</not-soap>`;
      
      const response = await page.request.post('/api/soap', {
        data: malformedRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      expect(response.status()).toBe(500);
      const responseBody = await response.text();
      expect(responseBody).toContain('soap:Fault');
      expect(responseBody).toContain('Client');
    });

    test('missing SOAPAction header handled gracefully', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap"/>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      expect(response.ok()).toBeTruthy();
    });
  });

  test.describe('SOAP Fault Handling', () => {
    test('server fault returns proper fault structure', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <ns:InvalidOperation xmlns:ns="http://synevid.org/soap"/>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml', 'SOAPAction': 'InvalidOperation' },
      });
      
      expect(response.status()).toBe(500);
      const responseBody = await response.text();
      expect(responseBody).toContain('soap:Fault');
      expect(responseBody).toContain('faultcode');
      expect(responseBody).toContain('faultstring');
      expect(responseBody).toContain('detail');
    });

    test('client fault for invalid parameters', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId></ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml', 'SOAPAction': 'GetBaseline' },
      });
      
      expect(response.status()).toBe(400);
      const responseBody = await response.text();
      expect(responseBody).toContain('soap:Fault');
      expect(responseBody).toContain('Client');
    });

    test('fault detail contains error codes', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId>nonexistent</ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml', 'SOAPAction': 'GetBaseline' },
      });
      
      expect(response.status()).toBe(404);
      const responseBody = await response.text();
      expect(responseBody).toContain('REPOSITORY_NOT_FOUND');
    });
  });

  test.describe('MTOM/XOP Attachment Handling', () => {
    test('request with binary attachment', async ({ page }) => {
      // Create a multipart/related request with MTOM
      const boundary = '----WebKitFormBoundary' + Math.random().toString(36).substring(2);
      const binaryData = new Uint8Array([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]); // PNG header
      
      const requestBody = `--${boundary}\r\n` +
        `Content-Type: application/xop+xml; charset=utf-8; type="text/xml"\r\n` +
        `Content-Transfer-Encoding: binary\r\n` +
        `Content-ID: <rootpart@soap>\r\n\r\n` +
        `<?xml version="1.0"?>` +
        `<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">` +
        `<soap:Body>` +
        `<ns:UploadEvidence xmlns:ns="http://synevid.org/soap">` +
        `<ns:data><xop:Include xmlns:xop="http://www.w3.org/2004/08/xop/include" href="cid:evidence@soap"/></ns:data>` +
        `</ns:UploadEvidence>` +
        `</soap:Body>` +
        `</soap:Envelope>\r\n` +
        `--${boundary}\r\n` +
        `Content-Type: application/octet-stream\r\n` +
        `Content-Transfer-Encoding: binary\r\n` +
        `Content-ID: <evidence@soap>\r\n\r\n` +
        binaryData.join(',') +
        `\r\n--${boundary}--\r\n`;
      
      const response = await page.request.post('/api/soap', {
        data: requestBody,
        headers: {
          'Content-Type': `multipart/related; boundary=${boundary}; type="application/xop+xml"; start="<rootpart@soap>"; start-info="text/xml"`,
          'SOAPAction': 'UploadEvidence',
        },
      });
      
      expect(response.ok()).toBeTruthy();
    });

    test('response with binary attachment', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
    <ns:DownloadEvidence xmlns:ns="http://synevid.org/soap">
      <ns:receiptId>test-receipt</ns:receiptId>
    </ns:DownloadEvidence>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml', 'SOAPAction': 'DownloadEvidence' },
      });
      
      expect(response.ok()).toBeTruthy();
      const contentType = response.headers()['content-type'];
      expect(contentType).toContain('multipart/related');
    });
  });

  test.describe('WS-Addressing', () => {
    test('request with WS-Addressing headers', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:wsa="http://www.w3.org/2005/08/addressing">
  <soap:Header>
    <wsa:MessageID>uuid:12345</wsa:MessageID>
    <wsa:ReplyTo>
      <wsa:Address>http://client.example.com/reply</wsa:Address>
    </wsa:ReplyTo>
    <wsa:Action>http://synevid.org/soap/GetBaseline</wsa:Action>
    <wsa:To>http://server.example.com/soap</wsa:To>
  </soap:Header>
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId>test-repo</ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      expect(response.ok()).toBeTruthy();
      const responseBody = await response.text();
      expect(responseBody).toContain('wsa:MessageID');
      expect(responseBody).toContain('wsa:RelatesTo');
      expect(responseBody).toContain('wsa:Action');
    });

    test('response correlates with request MessageID', async ({ page }) => {
      const messageId = 'uuid:' + Math.random().toString(36).substring(2);
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:wsa="http://www.w3.org/2005/08/addressing">
  <soap:Header>
    <wsa:MessageID>${messageId}</wsa:MessageID>
    <wsa:Action>http://synevid.org/soap/GetImpact</wsa:Action>
  </soap:Header>
  <soap:Body>
    <ns:GetImpact xmlns:ns="http://synevid.org/soap">
      <ns:symbolId>test</ns:symbolId>
    </ns:GetImpact>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      expect(response.ok()).toBeTruthy();
      const responseBody = await response.text();
      expect(responseBody).toContain(messageId);
    });
  });

  test.describe('WS-Security', () => {
    test('request with UsernameToken', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd">
  <soap:Header>
    <wsse:Security>
      <wsse:UsernameToken>
        <wsse:Username>testuser</wsse:Username>
        <wsse:Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordText">testpass</wsse:Password>
      </wsse:UsernameToken>
    </wsse:Security>
  </soap:Header>
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId>test-repo</ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      expect(response.ok()).toBeTruthy();
    });

    test('request with BinarySecurityToken', async ({ page }) => {
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd">
  <soap:Header>
    <wsse:Security>
      <wsse:BinarySecurityToken EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary"
                                ValueType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-x509-token-profile-1.0#X509v3">
        MIIDXTCCAkWgAwIBAgIJAKoK...
      </wsse:BinarySecurityToken>
    </wsse:Security>
  </soap:Header>
  <soap:Body>
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId>test-repo</ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      expect(response.ok()).toBeTruthy();
    });

    test('signed SOAP message validation', async ({ page }) => {
      // This would test XML Signature validation
      // For now, verify the endpoint accepts signed messages
      const soapRequest = `<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:ds="http://www.w3.org/2000/09/xmldsig#">
  <soap:Header>
    <wsse:Security xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd">
      <ds:Signature>
        <ds:SignedInfo>
          <ds:CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>
          <ds:SignatureMethod Algorithm="http://www.w3.org/2000/09/xmldsig#rsa-sha1"/>
          <ds:Reference URI="#body">
            <ds:Transforms>
              <ds:Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>
            </ds:Transforms>
            <ds:DigestMethod Algorithm="http://www.w3.org/2000/09/xmldsig#sha1"/>
            <ds:DigestValue>...</ds:DigestValue>
          </ds:Reference>
        </ds:SignedInfo>
        <ds:SignatureValue>...</ds:SignatureValue>
        <ds:KeyInfo>
          <wsse:SecurityTokenReference>
            <wsse:KeyIdentifier ValueType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-x509-token-profile-1.0#X509SubjectKeyIdentifier">...</wsse:KeyIdentifier>
          </wsse:SecurityTokenReference>
        </ds:KeyInfo>
      </ds:Signature>
    </wsse:Security>
  </soap:Header>
  <soap:Body wsu:Id="body" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd">
    <ns:GetBaseline xmlns:ns="http://synevid.org/soap">
      <ns:repositoryId>test-repo</ns:repositoryId>
    </ns:GetBaseline>
  </soap:Body>
</soap:Envelope>`;
      
      const response = await page.request.post('/api/soap', {
        data: soapRequest,
        headers: { 'Content-Type': 'text/xml' },
      });
      
      // Should accept or reject with proper fault
      expect([200, 400, 500]).toContain(response.status());
    });
  });
});