<schema xmlns="http://purl.oclc.org/dsdl/schematron">
  <pattern id="library">
    <rule abstract="true" id="dated">
      <assert test="@date">needs a date</assert>
    </rule>
    <rule abstract="true" id="identified">
      <extends rule="dated"/>
      <assert test="@id">needs an id</assert>
    </rule>
  </pattern>
  <pattern>
    <rule context="invoice">
      <p>Paragraphs are allowed in a rule, and change nothing.</p>
      <assert test="total">needs a total</assert>
      <extends rule="identified"/>
      <extends rule="lined"/>
    </rule>
  </pattern>
  <pattern id="later">
    <rule abstract="true" id="lined">
      <assert test="line">needs a line</assert>
    </rule>
  </pattern>
</schema>
