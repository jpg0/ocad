require "base64"
require "json"
require "minitest/autorun"
require "socket"
require "tmpdir"

module FileHandlers
  class Base
  end
end

require_relative "../lib/ocad_manyfold/client"
require_relative "../app/lib/file_handlers/ocad"
require_relative "../app/lib/file_handlers/ocad_editor"

class MockHttpServer
  attr_reader :requests, :port

  def initialize(&handler)
    @handler = handler
    @requests = []
    @server = TCPServer.new("127.0.0.1", 0)
    @port = @server.addr[1]
    @running = true
    @thread = Thread.new { serve_loop }
  end

  def base_url
    "http://127.0.0.1:#{@port}"
  end

  def stop
    @running = false
    @server.close unless @server.closed?
    @thread.join(2)
  end

  private

  def serve_loop
    while @running
      socket = begin
        @server.accept
      rescue IOError, Errno::EBADF
        break
      end
      handle_connection(socket)
    end
  end

  def handle_connection(socket)
    request_line = socket.gets
    return unless request_line

    method, path, _version = request_line.strip.split(" ", 3)
    headers = {}
    while (line = socket.gets)
      break if line == "\r\n" || line == "\n"

      key, value = line.split(":", 2)
      headers[key.strip.downcase] = value.to_s.strip
    end

    content_length = headers.fetch("content-length", "0").to_i
    body = content_length.positive? ? socket.read(content_length) : ""
    req = { method: method, path: path, headers: headers, body: body }
    @requests << req

    status, content_type, resp_body = @handler.call(req)
    resp_bytes = resp_body.b
    socket.write("HTTP/1.1 #{status}\r\n")
    socket.write("Content-Type: #{content_type}\r\n")
    socket.write("Content-Length: #{resp_bytes.bytesize}\r\n")
    socket.write("Connection: close\r\n")
    socket.write("\r\n")
    socket.write(resp_bytes)
  ensure
    socket.close if socket && !socket.closed?
  end
end

class OcadManyfoldTest < Minitest::Test
  def setup
    @saved_env = {
      "OCAD_API_URL" => ENV["OCAD_API_URL"],
      "OCAD_AUTH_TOKEN" => ENV["OCAD_AUTH_TOKEN"],
      "OCAD_TESSELLATION_DEG" => ENV["OCAD_TESSELLATION_DEG"],
      "OCAD_EXPORT_TIMEOUT" => ENV["OCAD_EXPORT_TIMEOUT"],
      "OCAD_WEB_URL" => ENV["OCAD_WEB_URL"]
    }
  end

  def teardown
    @saved_env.each do |k, v|
      if v.nil?
        ENV.delete(k)
      else
        ENV[k] = v
      end
    end
  end

  def test_client_export_stl_and_step
    stl_bytes = "solid test\x00\x01\x02".b
    step_bytes = "ISO-10303-21;\nEND-ISO-10303-21;\n".b

    server = MockHttpServer.new do |req|
      if req[:path] == "/api/export/stl"
        ["200 OK", "model/stl", stl_bytes]
      elsif req[:path] == "/api/export/step"
        ["200 OK", "model/step", step_bytes]
      else
        ["404 Not Found", "application/json", JSON.generate(error: "not found")]
      end
    end

    files_map = { "part.step" => Base64.strict_encode64("step-data") }

    actual_stl = OcadManyfold::Client.export(
      source: "cube ~size:(v 10. 10. 10.) ()",
      format: "stl",
      filename: "box.ocad",
      files: files_map,
      deg: 3.5,
      base_url: server.base_url,
      token: "secret-tok"
    )
    assert_equal stl_bytes, actual_stl

    req_stl = server.requests.last
    assert_equal "POST", req_stl[:method]
    assert_equal "/api/export/stl", req_stl[:path]
    assert_equal "application/json", req_stl[:headers]["content-type"]
    assert_equal "model/stl", req_stl[:headers]["accept"]
    assert_equal "Bearer secret-tok", req_stl[:headers]["authorization"]
    parsed_stl = JSON.parse(req_stl[:body])
    assert_equal "ocad", parsed_stl["language"]
    assert_equal 3.5, parsed_stl["tessellation_deg"]
    assert_equal "box.ocad", parsed_stl["filename"]
    assert_equal files_map, parsed_stl["files"]

    actual_step = OcadManyfold::Client.export(
      source: "cube ~size:(v 10. 10. 10.) ()",
      format: "step",
      base_url: server.base_url
    )
    assert_equal step_bytes, actual_step
    assert_equal "model/step", server.requests.last[:headers]["accept"]
  ensure
    server&.stop
  end

  def test_client_export_raises_on_422_and_429
    server = MockHttpServer.new do |req|
      if req[:path] == "/api/export/stl"
        ["422 Unprocessable Entity", "application/json", JSON.generate(error: "syntax error")]
      else
        ["429 Too Many Requests", "application/json", JSON.generate(error: "rate limited")]
      end
    end

    err_422 = assert_raises(OcadManyfold::Client::Error) do
      OcadManyfold::Client.export(source: "bad", format: "stl", base_url: server.base_url)
    end
    assert_match(/HTTP 422/, err_422.message)
    assert_match(/syntax error/, err_422.message)

    err_429 = assert_raises(OcadManyfold::Client::Error) do
      OcadManyfold::Client.export(source: "bad", format: "step", base_url: server.base_url)
    end
    assert_match(/HTTP 429/, err_429.message)
    assert_match(/rate limited/, err_429.message)
  ensure
    server&.stop
  end

  def test_collect_step_companions
    Dir.mktmpdir do |dir|
      ocad_path = File.join(dir, "main.ocad")
      File.write(ocad_path, 'import_step "part.step"')
      File.binwrite(File.join(dir, "part.step"), "PART-1")
      File.binwrite(File.join(dir, "extra.STP"), "PART-2")
      File.binwrite(File.join(dir, "ignore.stl"), "NOT-STEP")
      File.binwrite(File.join(dir, ".hidden.step"), "HIDDEN")
      File.binwrite(File.join(dir, ".hidden_dir_skip"), "SKIP")
      Dir.mkdir(File.join(dir, ".secret"))
      File.binwrite(File.join(dir, ".secret", "nope.step"), "NOPE")
      Dir.mkdir(File.join(dir, "sub"))
      File.binwrite(File.join(dir, "sub", "nested.step"), "NESTED")

      companions = OcadManyfold::Client.collect_step_companions(ocad_path, 'import_step "part.step"')
      assert_equal(
        {
          "extra.STP" => Base64.strict_encode64("PART-2"),
          "part.step" => Base64.strict_encode64("PART-1"),
          "sub/nested.step" => Base64.strict_encode64("NESTED")
        },
        companions
      )

      empty = OcadManyfold::Client.collect_step_companions(ocad_path, "cube ~size:(v 1. 1. 1.) ()")
      assert_equal({}, empty)
    end
  end

  def test_file_handler_ocad_convert_end_to_end
    expected_stl = "BINARY-STL-OUT".b
    server = MockHttpServer.new do |_req|
      ["200 OK", "model/stl", expected_stl]
    end

    ENV["OCAD_API_URL"] = server.base_url
    ENV["OCAD_AUTH_TOKEN"] = "handler-token"

    Dir.mktmpdir do |dir|
      in_path = File.join(dir, "widget.ocad")
      out_path = File.join(dir, "widget.stl")
      File.write(in_path, 'import_step "bracket.step"')
      File.binwrite(File.join(dir, "bracket.step"), "STEP-BODY")

      assert FileHandlers::Ocad.available?
      returned = FileHandlers::Ocad.convert(in_path, out_path, output_type: "model/stl")
      assert_equal out_path, returned
      assert_equal expected_stl, File.binread(out_path)

      req = server.requests.first
      assert_equal "/api/export/stl", req[:path]
      assert_equal "Bearer handler-token", req[:headers]["authorization"]
      payload = JSON.parse(req[:body])
      assert_equal "widget.ocad", payload["filename"]
      assert_equal({ "bracket.step" => Base64.strict_encode64("STEP-BODY") }, payload["files"])
    end
  ensure
    server&.stop
  end

  def test_file_handler_ocad_editor_open_url_for
    fake_model = Struct.new(:public_id, :id).new("abc123", 42)
    fake_file = Struct.new(:model, :filename).new(fake_model, "my part.ocad")

    ENV.delete("OCAD_WEB_URL")
    refute FileHandlers::OcadEditor.available?
    assert_nil FileHandlers::OcadEditor.open_url_for(fake_file)

    ENV["OCAD_WEB_URL"] = "https://ocad.example.com/"
    assert FileHandlers::OcadEditor.available?
    assert_equal(
      "https://ocad.example.com/?manyfold=abc123&file=my+part.ocad",
      FileHandlers::OcadEditor.open_url_for(fake_file)
    )
  end
end
