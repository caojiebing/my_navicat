param([string]$OpenSsl = 'openssl.exe')

$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot '../../.test-runtime/compose-certs'
New-Item -ItemType Directory -Force -Path $target | Out-Null
$target = (Resolve-Path -LiteralPath $target).Path
foreach ($name in @('ca.pem', 'ca-key.pem', 'leaf.pem', 'leaf-key.pem')) {
    if (Test-Path -LiteralPath (Join-Path $target $name)) {
        throw "Test certificates already exist in $target."
    }
}

function Invoke-CertificateTool {
    & $OpenSsl @args
    if ($LASTEXITCODE -ne 0) { throw 'OpenSSL could not create the test certificates.' }
}

Push-Location $target
try {
    Invoke-CertificateTool req -x509 -newkey rsa:2048 -sha256 -days 7 -nodes -subj '/CN=DataPilot fixture CA' -addext 'basicConstraints=critical,CA:TRUE' -keyout ca-key.pem -out ca.pem
    Invoke-CertificateTool req -new -newkey rsa:2048 -nodes -subj '/CN=localhost' -keyout leaf-key.pem -out leaf.csr
    @('subjectAltName=DNS:localhost,IP:127.0.0.1', 'extendedKeyUsage=serverAuth') | Set-Content -Encoding ascii -LiteralPath leaf.ext
    Invoke-CertificateTool x509 -req -in leaf.csr -CA ca.pem -CAkey ca-key.pem -CAcreateserial -out leaf.pem -days 7 -sha256 -extfile leaf.ext
} finally {
    Pop-Location
}
