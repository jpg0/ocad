require "base64"
require "json"
require "net/http"
require "pathname"
require "uri"

module OcadManyfold
  class Client
    class Error < StandardError; end

    MAX_COMPANION_FILES = 16
    MAX_COMPANION_BYTES = 20 * 1024 * 1024
    DEFAULT_TESSELLATION_DEG = 5.0
    DEFAULT_TIMEOUT_SECS = 60
    STEP_EXTENSIONS = %w[.step .stp].freeze

    def self.base_url
      value = ENV["OCAD_API_URL"]
      return nil if value.nil?

      trimmed = value.strip.sub(%r{/+\z}, "")
      trimmed.empty? ? nil : trimmed
    end

    def self.configured?
      !base_url.nil?
    end

    def self.auth_token
      value = ENV["OCAD_AUTH_TOKEN"]
      return nil if value.nil?

      trimmed = value.strip
      trimmed.empty? ? nil : trimmed
    end

    def self.default_deg
      raw = ENV["OCAD_TESSELLATION_DEG"]
      return DEFAULT_TESSELLATION_DEG if raw.nil? || raw.strip.empty?

      parsed = Float(raw)
      parsed.positive? ? parsed : DEFAULT_TESSELLATION_DEG
    rescue ArgumentError
      DEFAULT_TESSELLATION_DEG
    end

    def self.timeout_secs
      raw = ENV["OCAD_EXPORT_TIMEOUT"]
      return DEFAULT_TIMEOUT_SECS if raw.nil? || raw.strip.empty?

      parsed = Integer(raw, 10)
      parsed.positive? ? parsed : DEFAULT_TIMEOUT_SECS
    rescue ArgumentError
      DEFAULT_TIMEOUT_SECS
    end

    def self.collect_step_companions(
      source_path,
      source_text = nil,
      max_files: MAX_COMPANION_FILES,
      max_total_bytes: MAX_COMPANION_BYTES
    )
      return {} if !source_text.nil? && !source_text.include?("import_step")

      base_dir = File.directory?(source_path) ? source_path : File.dirname(source_path)
      return {} unless Dir.exist?(base_dir)

      real_base = File.realpath(base_dir)
      base_pathname = Pathname.new(base_dir)
      real_prefix = real_base == File::SEPARATOR ? real_base : "#{real_base}#{File::SEPARATOR}"

      companions = {}
      total_bytes = 0
      queue = [base_dir]

      until queue.empty? || companions.length >= max_files
        current_dir = queue.shift
        entries = Dir.children(current_dir).sort

        entries.each do |name|
          next if name.start_with?(".")
          break if companions.length >= max_files

          full_path = File.join(current_dir, name)
          begin
            real_path = File.realpath(full_path)
          rescue Errno::ENOENT, Errno::EACCES
            next
          end

          next unless real_path == real_base || real_path.start_with?(real_prefix)

          if File.directory?(real_path)
            queue << full_path unless File.symlink?(full_path)
            next
          end

          next unless File.file?(real_path)
          next unless STEP_EXTENSIONS.include?(File.extname(name).downcase)

          raw = File.binread(real_path)
          next if total_bytes + raw.bytesize > max_total_bytes

          rel_path = Pathname.new(full_path).relative_path_from(base_pathname).to_s.tr(File::SEPARATOR, "/")
          companions[rel_path] = Base64.strict_encode64(raw)
          total_bytes += raw.bytesize
        end
      end

      companions
    end

    def self.export(
      source:,
      format:,
      filename: nil,
      files: {},
      deg: nil,
      deadline_ms: nil,
      base_url: self.base_url,
      token: self.auth_token,
      timeout: self.timeout_secs
    )
      fmt = format.to_s.downcase
      raise ArgumentError, "Unsupported export format: #{format}" unless fmt == "stl" || fmt == "step"
      raise Error, "OCAD_API_URL is not configured" if base_url.nil? || base_url.empty?

      uri = URI("#{base_url.sub(%r{/+\z}, "")}/api/export/#{fmt}")
      payload = {
        source: source.to_s,
        language: "ocad",
        tessellation_deg: (deg || default_deg).to_f
      }
      payload[:filename] = filename.to_s if !filename.nil? && !filename.to_s.empty?
      payload[:deadline_ms] = deadline_ms unless deadline_ms.nil?
      payload[:files] = files if !files.nil? && !files.empty?

      request = Net::HTTP::Post.new(uri.request_uri)
      request["Content-Type"] = "application/json"
      request["Accept"] = fmt == "stl" ? "model/stl" : "model/step"
      request["Authorization"] = "Bearer #{token}" if !token.nil? && !token.empty?
      request.body = JSON.generate(payload)

      http = Net::HTTP.new(uri.host, uri.port)
      http.use_ssl = (uri.scheme == "https")
      http.open_timeout = [timeout, 10].min
      http.read_timeout = timeout

      response = http.request(request)
      return response.body.b if response.is_a?(Net::HTTPSuccess)

      msg = extract_error_message(response.body.to_s)
      raise Error, "OCAD export failed (HTTP #{response.code}): #{msg}"
    end

    def self.extract_error_message(body)
      parsed = JSON.parse(body)
      parsed["error"] || body
    rescue JSON::ParserError
      body
    end
  end
end
